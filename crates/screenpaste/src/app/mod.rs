//! The app: the hidden main window, the tray icon, the global hotkeys, and the commands
//! the other windows post to it.
//!
//! Every window posts work here with [`post`] instead of calling into the app directly:
//! the command waits in a queue and runs on the main window's next message, when no other
//! window handler is borrowed. That keeps Win32's re-entrant messaging away from the
//! `RefCell`s, and lets commands open modal UI (menus, message boxes) safely.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::Write as _;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::geom::PixelRect;
use screenpaste_core::image::BgraImage;
use screenpaste_core::settings::app_settings::AppSettings;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, PostQuitMessage, RegisterWindowMessageW, WINDOW_EX_STYLE, WM_APP,
    WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WS_OVERLAPPED,
};
use windows::core::w;

use crate::win::tray::{self, BalloonIcon, MenuItem};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};
use crate::win::{self, paths};

/// Posted to the main window when the command queue has work.
const WM_APP_COMMAND: u32 = WM_APP + 1;
/// The tray icon's callback message.
const WM_APP_TRAY: u32 = WM_APP + 2;
/// NOTIFYICON_VERSION_4 puts the event in LOWORD(lParam); NIN_SELECT is a left click.
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;

/// How a capture was asked for (C# `CaptureMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Normal,
    Copy,
    Pin,
    CopyAndPin,
    LastAreaCopy,
    FullScreenCopy,
    ActiveWindow,
    ActiveScreen,
}

/// Work for the app, posted from any window.
pub enum AppCommand {
    StartCapture {
        mode: CaptureMode,
        preset: Option<PixelRect>,
    },
    CaptureClosed,
    /// Show `image` as a pin with its top-left at `at` (physical px).
    Pin {
        image: Arc<BgraImage>,
        at: (i32, i32),
    },
    Balloon {
        text: String,
        icon: BalloonIcon,
    },
    TrayMenu,
    OpenSaveFolder,
    Exit,
    /// A window handler panicked: close the capture and say so.
    HandlerPanicked(String),
}

thread_local! {
    static QUEUE: RefCell<VecDeque<AppCommand>> = const { RefCell::new(VecDeque::new()) };
    static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static SETTINGS: RefCell<AppSettings> = RefCell::new(AppSettings::default());
}

/// Queue `cmd` for the app.
pub fn post(cmd: AppCommand) {
    QUEUE.with(|q| q.borrow_mut().push_back(cmd));
    let main = MAIN.with(Cell::get);
    if !main.0.is_null() {
        // SAFETY: posting to our own window; a failure leaves the command for the next drain.
        unsafe {
            let _ = PostMessageW(Some(main), WM_APP_COMMAND, WPARAM(0), LPARAM(0));
        }
    }
}

/// The main (hidden) window, for owning dialogs and the clipboard.
pub fn main_hwnd() -> HWND {
    MAIN.with(Cell::get)
}

/// A copy of the current settings.
pub fn settings() -> AppSettings {
    SETTINGS.with(|s| s.borrow().clone())
}

/// Change the settings and save them.
pub fn update_settings(change: impl FnOnce(&mut AppSettings)) {
    SETTINGS.with(|s| {
        let mut s = s.borrow_mut();
        change(&mut s);
        if let Err(e) = s.save(&paths::settings_path()) {
            log_error(&format!("saving settings failed: {e}"));
        }
    });
}

/// Append a line to crash.log (best effort; never fails while reporting a failure).
pub fn log_error(text: &str) {
    let path = paths::crash_log_path();
    let _ = std::fs::create_dir_all(paths::config_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[{}] {text}\n", timestamp());
    }
}

/// Local time as `yyyy-MM-dd HH:mm:ss`.
pub fn timestamp() -> String {
    let t = local_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// Local time as `yyyyMMdd_HHmmss`, for file names.
pub fn file_stamp() -> String {
    let t = local_time();
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn local_time() -> windows::Win32::Foundation::SYSTEMTIME {
    // SAFETY: GetLocalTime has no preconditions.
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }
}

/// The app's state, owned by the main window's handler.
struct App {
    hwnd: HWND,
    taskbar_created: u32,
    overlay: Option<HWND>,
}

impl App {
    fn tray_tip(&self) -> String {
        let s = settings();
        if s.capture_hotkey_enabled && !s.capture_hotkey.trim().is_empty() {
            loc::tf("tray.tip", &[&s.capture_hotkey.trim()])
        } else {
            loc::t("tray.tipNoHotkey")
        }
    }

    fn start(&mut self) {
        tray::add(self.hwnd, WM_APP_TRAY, &self.tray_tip());
        let s = settings();
        let text = if s.capture_hotkey_enabled && !s.capture_hotkey.trim().is_empty() {
            loc::tf("tray.started", &[&s.capture_hotkey.trim()])
        } else {
            loc::t("tray.startedNoHotkey")
        };
        tray::balloon(self.hwnd, "ScreenPaste", &text, BalloonIcon::Info);
    }

    fn run(&mut self, cmd: AppCommand) {
        match cmd {
            AppCommand::StartCapture { mode, preset } => self.start_capture(mode, preset),
            AppCommand::CaptureClosed => self.overlay = None,
            AppCommand::Pin { image, at } => crate::pin::open(image, at),
            AppCommand::Balloon { text, icon } => {
                tray::balloon(self.hwnd, "ScreenPaste", &text, icon)
            }
            AppCommand::TrayMenu => self.tray_menu(),
            AppCommand::OpenSaveFolder => {
                let dir = settings().save_directory;
                let _ = std::fs::create_dir_all(&dir);
                win::shell_open(&dir);
            }
            AppCommand::Exit => {
                if let Some(o) = self.overlay.take() {
                    // SAFETY: destroying our own overlay window.
                    unsafe {
                        let _ = DestroyWindow(o);
                    }
                }
                // SAFETY: destroying our own main window ends the message loop.
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            AppCommand::HandlerPanicked(text) => {
                log_error(&text);
                if let Some(o) = self.overlay.take() {
                    // SAFETY: destroying our own overlay window.
                    unsafe {
                        let _ = DestroyWindow(o);
                    }
                }
                tray::balloon(
                    self.hwnd,
                    "ScreenPaste",
                    &loc::tf("msg.captureFail", &[&text]),
                    BalloonIcon::Error,
                );
            }
        }
    }

    fn start_capture(&mut self, mode: CaptureMode, preset: Option<PixelRect>) {
        if let Some(o) = self.overlay {
            crate::overlay::activate(o);
            return;
        }
        match crate::overlay::open(mode, preset) {
            Ok(hwnd) => self.overlay = Some(hwnd),
            Err(e) => tray::balloon(
                self.hwnd,
                "ScreenPaste",
                &loc::tf("msg.captureFail", &[&e]),
                BalloonIcon::Error,
            ),
        }
    }

    fn tray_menu(&mut self) {
        const CAPTURE: u32 = 1;
        const OPEN_FOLDER: u32 = 2;
        const EXIT: u32 = 3;
        let s = settings();
        let with_hotkey = |label: String, hotkey: &str| {
            if hotkey.trim().is_empty() {
                label
            } else {
                format!("{label} ({})", hotkey.trim())
            }
        };
        let items = [
            MenuItem::command(
                CAPTURE,
                with_hotkey(loc::t("tray.capture"), &s.capture_hotkey),
            ),
            MenuItem::Separator,
            MenuItem::command(OPEN_FOLDER, loc::t("tray.openFolder")),
            MenuItem::Separator,
            MenuItem::command(EXIT, loc::t("tray.exit")),
        ];
        match tray::show_menu(self.hwnd, &items) {
            CAPTURE => post(AppCommand::StartCapture {
                mode: CaptureMode::Normal,
                preset: None,
            }),
            OPEN_FOLDER => post(AppCommand::OpenSaveFolder),
            EXIT => post(AppCommand::Exit),
            _ => {}
        }
    }

    fn drain(&mut self) {
        while let Some(cmd) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
            self.run(cmd);
        }
    }
}

impl Handler for App {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let result = match msg {
            WM_APP_COMMAND => Some(LRESULT(0)),
            WM_APP_TRAY => {
                match (lparam.0 as u32) & 0xFFFF {
                    WM_LBUTTONDBLCLK => {
                        post(AppCommand::StartCapture { mode: CaptureMode::Normal, preset: None })
                    }
                    WM_RBUTTONUP | 0x007B /* WM_CONTEXTMENU */ => post(AppCommand::TrayMenu),
                    NIN_SELECT | NIN_KEYSELECT => {}
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_HOTKEY => {
                let _ = wparam;
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                tray::remove(hwnd);
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            m if m == self.taskbar_created && m != 0 => {
                // Explorer restarted: the icon is gone and must be added again.
                tray::add(self.hwnd, WM_APP_TRAY, &self.tray_tip());
                Some(LRESULT(0))
            }
            _ => None,
        };
        self.drain();
        result
    }
}

const MAIN_CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Main");

/// Load the settings, create the main window and the tray icon.
pub fn start() -> windows::core::Result<()> {
    let mut s = AppSettings::load(&paths::settings_path());
    s.ensure_save_directory(&paths::default_save_dir().to_string_lossy());
    loc::init(Some(&s.language), &win::ui_culture());
    SETTINGS.with(|cell| *cell.borrow_mut() = s);

    window::set_panic_hook(|_, text| post(AppCommand::HandlerPanicked(text)));

    // SAFETY: registering a well-known broadcast message name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let app = Rc::new(RefCell::new(App {
        hwnd: HWND::default(),
        taskbar_created,
        overlay: None,
    }));
    let hwnd = window::create(
        &CreateSpec {
            class: &MAIN_CLASS,
            title: "ScreenPaste",
            ex_style: WINDOW_EX_STYLE(0),
            style: WS_OVERLAPPED,
            bounds: PixelRect::new(0, 0, 0, 0),
            owner: None,
        },
        app.clone(),
    )?;
    MAIN.with(|m| m.set(hwnd));
    {
        let mut a = app.borrow_mut();
        a.hwnd = hwnd;
        a.start();
    }
    // `--capture` starts a capture right away (handy for testing and for shortcuts).
    if std::env::args().any(|a| a == "--capture") {
        post(AppCommand::StartCapture {
            mode: CaptureMode::Normal,
            preset: None,
        });
    }
    Ok(())
}
