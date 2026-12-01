//! The app: the hidden main window, the tray icon, the global hotkeys, and the commands
//! the other windows post to it.
//!
//! Every window posts work here with [`post`] instead of calling into the app directly,
//! and so does the main window itself (hotkeys, timers, tray clicks): the command waits in
//! a queue and [`drain`] runs it from the message loop, outside every window handler. That
//! keeps Win32's re-entrant messaging away from the `RefCell`s and lets commands open modal
//! UI (menus, dialogs, message boxes). Messages that arrive while a command's modal loop
//! runs are queued, not lost: they run once it returns.

mod hotkeys;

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
    WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_TIMER,
    WS_OVERLAPPED,
};
use windows::core::w;

use crate::win::tray::{self, BalloonIcon, MenuItem};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};
use crate::win::{self, paths};

/// Posted to the main window when the command queue has work.
const WM_APP_COMMAND: u32 = WM_APP + 1;
/// The tray icon's callback message.
const WM_APP_TRAY: u32 = WM_APP + 2;
/// Posted by recording worker threads to wake the app: their results wait in the recording
/// module until `drain` calls `recording::deliver_worker_events`.
pub const WM_APP_RECORDING: u32 = WM_APP + 3;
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
    /// Region recording: the toggle, its windows' events and its workers' results.
    Recording(crate::recording::RecordingCommand),
    OpenSaveFolder,
    Exit,
    /// A window handler panicked: close the capture and say so.
    HandlerPanicked {
        hwnd: isize,
        text: String,
    },
    /// A capture in a snip mode that picks its area up front (hotkeys).
    SnipMode(CaptureMode),
    /// An area was snipped (screen px): the last area for R / Shift+R and LastAreaCopy.
    AreaSnipped(PixelRect),
    ToggleRecord,
    OpenCustomSnip,
    PasteOrRestore,
    TogglePinsVisible,
    MakePinsClickable,
    ToggleClickThroughAtCursor,
    ClearSnipHistory,
    ToggleCaptureHotkey,
    OpenSettings,
    OpenAbout,
    /// The settings changed (settings window): language, startup, hotkeys, tray.
    ApplySettingsChanged,
    /// Let the global hotkeys go while a hotkey field reads keys, or take them back.
    HoldHotkeys(bool),
    /// A global hotkey was pressed (its id).
    Hotkey(i32),
    /// One of the main window's timers fired (its id).
    Timer(usize),
    /// Explorer restarted: add the tray icon again.
    TrayReAdd,
    /// A pin's modal work (its menu, save and print dialogs, messages) or the global Esc.
    PinTask(crate::pin::PinTask),
    /// Run a task from the command handling, where modal UI is safe (a window's dialogs:
    /// the capture overlay's save, print, colour and confirmation dialogs).
    Run(Box<dyn FnOnce()>),
    /// Start a capture with `preset` chosen after `seconds` (the custom snip dialog).
    DelayedCapture {
        seconds: f64,
        preset: Option<PixelRect>,
    },
}

thread_local! {
    static QUEUE: RefCell<VecDeque<AppCommand>> = const { RefCell::new(VecDeque::new()) };
    static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static SETTINGS: RefCell<AppSettings> = RefCell::new(AppSettings::default());
    /// The app's state; borrowed only while [`drain`] runs commands.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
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
    /// Exit ran: the queue is only drained from now on.
    exiting: bool,
    overlay: Option<HWND>,
    hotkeys: hotkeys::HotkeyState,
    /// The last snipped area (screen px), for LastAreaCopy.
    last_area: Option<PixelRect>,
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
        self.register_hotkeys(true);
    }

    fn run(&mut self, cmd: AppCommand) {
        match cmd {
            AppCommand::StartCapture { mode, preset } => self.start_capture(mode, preset),
            AppCommand::CaptureClosed => {
                self.overlay = None;
                crate::pin::set_capture_active(false);
            }
            AppCommand::Pin { image, at } => crate::pin::open(image, at),
            AppCommand::Balloon { text, icon } => {
                tray::balloon(self.hwnd, "ScreenPaste", &text, icon)
            }
            AppCommand::TrayMenu => self.tray_menu(),
            AppCommand::Recording(cmd) => crate::recording::run(cmd),
            AppCommand::OpenSaveFolder => {
                let dir = settings().save_directory;
                let _ = std::fs::create_dir_all(&dir);
                win::shell_open(&dir);
            }
            AppCommand::Exit => {
                // Whatever is still queued is dropped (see `drain`).
                self.exiting = true;
                // Open recording editors delete their intermediate clips as they close.
                crate::recording::close_all();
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
            AppCommand::HandlerPanicked { hwnd, text } => {
                log_error(&text);
                // Only a panic in the capture (or one that took it down) closes it; a pin's
                // or an editor's leaves the user's capture alone.
                let overlay_hit = self
                    .overlay
                    .is_some_and(|o| o.0 as isize == hwnd || !is_window(o));
                if overlay_hit {
                    if let Some(o) = self.overlay.take() {
                        if is_window(o) {
                            // SAFETY: destroying our own overlay window.
                            unsafe {
                                let _ = DestroyWindow(o);
                            }
                        }
                    }
                    // Its WM_DESTROY may never report the close: pins must take focus again.
                    crate::pin::set_capture_active(false);
                    tray::balloon(
                        self.hwnd,
                        "ScreenPaste",
                        &loc::tf("msg.captureFail", &[&text]),
                        BalloonIcon::Error,
                    );
                }
            }
            AppCommand::SnipMode(mode) => self.start_snip_mode(mode),
            AppCommand::AreaSnipped(area) => self.last_area = Some(area),
            AppCommand::PasteOrRestore => crate::pin::paste_or_restore(),
            AppCommand::TogglePinsVisible => crate::pin::toggle_all_visible(),
            AppCommand::MakePinsClickable => crate::pin::make_all_clickable(),
            AppCommand::ToggleClickThroughAtCursor => {
                let (x, y) = crate::win::screen::cursor_pos();
                crate::pin::toggle_click_through_at(x, y);
            }
            AppCommand::ClearSnipHistory => {
                self.last_area = None;
                crate::overlay::clear_snip_history();
                tray::balloon(
                    self.hwnd,
                    "ScreenPaste",
                    &loc::t("msg.historyCleared"),
                    BalloonIcon::Info,
                );
            }
            AppCommand::ToggleCaptureHotkey => self.toggle_capture_hotkey(),
            AppCommand::ApplySettingsChanged => {
                loc::init(Some(&settings().language), &win::ui_culture());
                win::startup::sync(settings().run_at_startup);
                crate::ui::refresh_theme();
                self.register_hotkeys(false);
                tray::set_tip(self.hwnd, &self.tray_tip());
            }
            AppCommand::HoldHotkeys(hold) => self.hold_hotkeys(hold),
            AppCommand::Hotkey(id) => self.on_hotkey(id),
            AppCommand::Timer(id) => self.on_timer(id),
            AppCommand::TrayReAdd => {
                tray::add(self.hwnd, WM_APP_TRAY, &self.tray_tip());
            }
            AppCommand::Run(task) => task(),
            AppCommand::PinTask(task) => crate::pin::run_task(task),
            AppCommand::ToggleRecord => crate::recording::toggle(),
            AppCommand::OpenSettings => crate::ui::settings_window::open(),
            AppCommand::OpenAbout => crate::ui::about::open(),
            AppCommand::OpenCustomSnip => match self.overlay {
                Some(o) => crate::overlay::activate(o),
                None => crate::ui::custom_snip::open(self.last_area),
            },
            AppCommand::DelayedCapture { seconds, preset } => self.start_after_delay(
                seconds,
                hotkeys::PendingSnip {
                    mode: CaptureMode::Normal,
                    preset,
                },
            ),
        }
    }

    fn start_capture(&mut self, mode: CaptureMode, preset: Option<PixelRect>) {
        // A capture that closed before its CaptureClosed was handled is gone already.
        if self.overlay.is_some_and(|o| !is_window(o)) {
            self.overlay = None;
            crate::pin::set_capture_active(false);
        }
        if let Some(o) = self.overlay {
            crate::overlay::activate(o);
            return;
        }
        match crate::overlay::open(mode, preset) {
            Ok(hwnd) => {
                self.overlay = Some(hwnd);
                crate::pin::set_capture_active(true);
            }
            Err(e) => tray::balloon(
                self.hwnd,
                "ScreenPaste",
                &loc::tf("msg.captureFail", &[&e]),
                BalloonIcon::Error,
            ),
        }
    }

    /// The tray menu, rebuilt each time so it shows the current hotkeys and states.
    fn tray_menu(&mut self) {
        const CAPTURE: u32 = 1;
        const CAPTURE_HOTKEY: u32 = 2;
        const CUSTOM_SNIP: u32 = 3;
        const RECORD: u32 = 4;
        const PASTE: u32 = 5;
        const HIDE_PINS: u32 = 6;
        const PINS_CLICKABLE: u32 = 7;
        const SETTINGS: u32 = 8;
        const OPEN_FOLDER: u32 = 9;
        const ABOUT: u32 = 10;
        const EXIT: u32 = 11;
        let s = settings();
        let with_hotkey = |label: String, hotkey: &str| {
            if hotkey.trim().is_empty() {
                label
            } else {
                format!("{label} ({})", hotkey.trim())
            }
        };
        let assigned = !s.capture_hotkey.trim().is_empty();
        let capture_hotkey = if assigned {
            s.capture_hotkey.trim().to_owned()
        } else {
            "\u{2014}".to_owned()
        };
        let capture_label = if s.capture_hotkey_enabled {
            s.capture_hotkey.as_str()
        } else {
            ""
        };
        let items = [
            MenuItem::command(CAPTURE, with_hotkey(loc::t("tray.capture"), capture_label)),
            MenuItem::Command {
                id: CAPTURE_HOTKEY,
                label: loc::tf("tray.captureHotkey", &[&capture_hotkey]),
                checked: assigned && s.capture_hotkey_enabled,
                enabled: assigned,
            },
            MenuItem::command(
                CUSTOM_SNIP,
                with_hotkey(loc::t("tray.customSnip"), &s.custom_snip_hotkey),
            ),
            MenuItem::command(
                RECORD,
                if crate::recording::is_recording() {
                    loc::t("tray.recordStop")
                } else {
                    with_hotkey(loc::t("tray.record"), &s.record_hotkey)
                },
            ),
            MenuItem::Separator,
            MenuItem::command(PASTE, with_hotkey(loc::t("tray.paste"), &s.paste_hotkey)),
            MenuItem::command(
                HIDE_PINS,
                with_hotkey(loc::t("tray.hidePins"), &s.hide_pins_hotkey),
            ),
            MenuItem::command(PINS_CLICKABLE, loc::t("tray.pinsClickable")),
            MenuItem::Separator,
            MenuItem::command(SETTINGS, loc::t("tray.settings")),
            MenuItem::command(OPEN_FOLDER, loc::t("tray.openFolder")),
            MenuItem::command(ABOUT, loc::t("tray.about")),
            MenuItem::Separator,
            MenuItem::command(EXIT, loc::t("tray.exit")),
        ];
        let cmd = match tray::show_menu(self.hwnd, &items) {
            CAPTURE => AppCommand::StartCapture {
                mode: CaptureMode::Normal,
                preset: None,
            },
            CAPTURE_HOTKEY => AppCommand::ToggleCaptureHotkey,
            CUSTOM_SNIP => AppCommand::OpenCustomSnip,
            RECORD => AppCommand::ToggleRecord,
            PASTE => AppCommand::PasteOrRestore,
            HIDE_PINS => AppCommand::TogglePinsVisible,
            PINS_CLICKABLE => AppCommand::MakePinsClickable,
            SETTINGS => AppCommand::OpenSettings,
            OPEN_FOLDER => AppCommand::OpenSaveFolder,
            ABOUT => AppCommand::OpenAbout,
            EXIT => AppCommand::Exit,
            _ => return,
        };
        post(cmd);
    }

    fn drain(&mut self) {
        loop {
            // Recording workers' results: checked on every round, because their wake-up
            // (WM_APP_RECORDING) is lost when a modal loop (the tray menu) dispatches it
            // while this handler is busy.
            crate::recording::deliver_worker_events();
            let Some(cmd) = QUEUE.with(|q| q.borrow_mut().pop_front()) else {
                break;
            };
            // After Exit nothing more runs: no tray icon added back, no capture opened.
            if !self.exiting {
                self.run(cmd);
            }
        }
    }
}

/// Whether `hwnd` is still a window.
fn is_window(hwnd: HWND) -> bool {
    // SAFETY: IsWindow accepts any handle value.
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)).as_bool() }
}

/// Run every queued command. Called by the message loop after each message, never from a
/// window handler; a nested call (a command's modal loop dispatching messages) returns at
/// once and leaves the queue to the outer one.
pub fn drain() {
    APP.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        if let Some(app) = guard.as_mut() {
            app.drain();
        }
    });
}

/// The hidden main window: it only turns its messages into commands, so it never needs the
/// app's state and none of its messages is dropped while a command runs.
struct MainWindow {
    taskbar_created: u32,
}

impl Handler for MainWindow {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            // The queue is drained by the message loop right after this message.
            WM_APP_COMMAND | WM_APP_RECORDING => {}
            WM_APP_TRAY => match (lparam.0 as u32) & 0xFFFF {
                WM_LBUTTONDBLCLK => post(AppCommand::StartCapture { mode: CaptureMode::Normal, preset: None }),
                WM_RBUTTONUP | 0x007B /* WM_CONTEXTMENU */ => post(AppCommand::TrayMenu),
                NIN_SELECT | NIN_KEYSELECT => {}
                _ => {}
            },
            WM_HOTKEY => post(AppCommand::Hotkey(wparam.0 as i32)),
            WM_TIMER => post(AppCommand::Timer(wparam.0)),
            WM_DISPLAYCHANGE => {
                post(AppCommand::Recording(
                    crate::recording::RecordingCommand::DisplayChanged,
                ));
                return None;
            }
            WM_DESTROY => {
                tray::remove(hwnd);
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
            m if m == self.taskbar_created && m != 0 => post(AppCommand::TrayReAdd),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

const MAIN_CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Main");

/// Load the settings, create the main window and the tray icon.
pub fn start() -> windows::core::Result<()> {
    let mut s = AppSettings::load(&paths::settings_path());
    s.ensure_save_directory(&paths::default_save_dir().to_string_lossy());
    loc::init(Some(&s.language), &win::ui_culture());
    SETTINGS.with(|cell| *cell.borrow_mut() = s);

    window::set_panic_hook(|hwnd, text| {
        post(AppCommand::HandlerPanicked {
            hwnd: hwnd.0 as isize,
            text,
        })
    });

    // SAFETY: registering a well-known broadcast message name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let main_window = Rc::new(RefCell::new(MainWindow { taskbar_created }));
    let mut app = App {
        hwnd: HWND::default(),
        exiting: false,
        overlay: None,
        hotkeys: hotkeys::HotkeyState::default(),
        last_area: None,
    };
    let hwnd = window::create(
        &CreateSpec {
            class: &MAIN_CLASS,
            title: "ScreenPaste",
            ex_style: WINDOW_EX_STYLE(0),
            style: WS_OVERLAPPED,
            bounds: PixelRect::new(0, 0, 0, 0),
            owner: None,
        },
        main_window,
    )?;
    MAIN.with(|m| m.set(hwnd));
    crate::pin::delete_stale_clips_in_background();
    app.hwnd = hwnd;
    app.start();
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    win::startup::sync(settings().run_at_startup);
    if settings().check_update_on_startup {
        crate::ui::update::check(true);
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
