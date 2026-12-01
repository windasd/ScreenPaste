//! Offers an available update (C# `UpdateWindow.cs`): download the installer and run it, then
//! exit so the installer can replace the files (it starts the app again); or open the release
//! page. The download runs on a worker thread and reports back with
//! [`WM_UI_DOWNLOADED`](super::WM_UI_DOWNLOADED).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::controls::{self, IDCANCEL, IDOK};
use super::form::{At, Form, Kind, Part};
use super::update::{self, UpdateInfo, Version};
use super::{Frame, WM_UI_DOWNLOADED, Which, WindowRef};
use crate::app::{self, AppCommand};
use crate::win::{self, window::ClassSpec, window::Handler};

const WIDTH: f64 = 460.0;
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Update");

/// Offer `info`, or bring the window already offering an update to the front.
pub fn open(info: UpdateInfo) {
    if super::activate_existing(Which::Update) {
        return;
    }
    if let Err(e) = try_open(info) {
        app::log_error(&format!("opening the update window failed: {e}"));
    }
}

fn try_open(info: UpdateInfo) -> Result<()> {
    let handler = Rc::new(RefCell::new(UpdateWindow { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &loc::t("upd.title"),
            resizable: false,
            topmost: false,
            tool: false,
            owner: None,
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd, info) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.update;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::Update, hwnd);
    super::show(hwnd, Some(focus));
    Ok(())
}

struct UpdateWindow {
    ui: Option<Ui>,
}

struct Ui {
    form: Form,
    info: UpdateInfo,
    message: HWND,
    notes: Option<HWND>,
    status: HWND,
    status_shown: bool,
    update: HWND,
    page: HWND,
    later: HWND,
}

impl Ui {
    fn build(hwnd: HWND, info: UpdateInfo) -> Result<Ui> {
        let mut form = Form::new(hwnd, false)?;
        let text = loc::tf("upd.available", &[&info.version, &Version::current()]);
        let message = form.label(Part::Body, &text)?;
        let notes = if info.notes.trim().is_empty() {
            None
        } else {
            Some(form.notes(Part::Body, info.notes.trim())?)
        };
        let status = form.static_text(Part::Body, Kind::Status, "")?;
        let update = form.button(Part::Body, &loc::t("upd.now"), Some(IDOK))?;
        let page = form.button(Part::Body, &loc::t("upd.openPage"), None)?;
        let later = form.button(Part::Body, &loc::t("upd.later"), Some(IDCANCEL))?;
        let mut ui = Ui {
            form,
            info,
            message,
            notes,
            status,
            status_shown: false,
            update,
            page,
            later,
        };
        ui.fit(At::Screen);
        Ok(ui)
    }

    fn fit(&mut self, at: At) {
        let f = &self.form;
        let mut items = vec![f.text_spaced(self.message, 0.0, 10.0)];
        if let Some(notes) = self.notes {
            items.push(f.text_spaced(notes, 0.0, 10.0));
        }
        if self.status_shown {
            items.push(f.text_spaced(self.status, 0.0, 8.0));
        }
        items.push(f.buttons(&[], &[self.update, self.page, self.later], 0.0));
        let width = f.px(WIDTH);
        let height = f.natural_height(&[], &items, &[], width);
        f.place(width, height, at);
        self.form.arrange(&[], &items, &[]);
    }

    fn set_status(&mut self, text: &str) {
        controls::set_text(self.status, text);
        self.status_shown = true;
        self.fit(At::Here);
    }

    fn set_busy(&self, busy: bool) {
        for b in [self.update, self.page, self.later] {
            controls::enable(b, !busy);
        }
    }

    /// Download the installer; a release without one opens its page instead.
    fn start_update(&mut self, hwnd: HWND) {
        let Some(url) = self.info.setup_url.clone() else {
            self.open_page(hwnd);
            return;
        };
        self.set_busy(true);
        self.set_status(&loc::t("upd.downloading"));
        update::download(url, WindowRef::of(hwnd));
    }

    fn downloaded(&mut self, hwnd: HWND, result: std::result::Result<PathBuf, String>) {
        let path = match result {
            Ok(path) => path,
            Err(e) => {
                app::log_error(&format!("downloading the update failed: {e}"));
                self.set_status(&loc::t("upd.failed"));
                self.set_busy(false);
                return;
            }
        };
        // Start the installer and exit so the files are not locked; the installer starts
        // the app again.
        if !run(&path) {
            self.open_page(hwnd);
            return;
        }
        close(hwnd);
        app::post(AppCommand::Exit);
    }

    fn open_page(&self, hwnd: HWND) {
        win::shell_open(&self.info.page_url);
        close(hwnd);
    }
}

/// Start the installer; false when it could not be.
fn run(path: &std::path::Path) -> bool {
    // SAFETY: ShellExecuteW with valid strings; a result above 32 means it started.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path.as_os_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

impl Handler for UpdateWindow {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (id, _) = super::command_of(wparam);
                let from = HWND(lparam.0 as _);
                if id == IDOK {
                    if controls::is_enabled(ui.update) {
                        ui.start_update(hwnd);
                    }
                } else if id == IDCANCEL {
                    if controls::is_enabled(ui.later) {
                        close(hwnd);
                    }
                } else if from == ui.page {
                    ui.open_page(hwnd);
                }
                Some(LRESULT(0))
            }
            m if m == WM_UI_DOWNLOADED => {
                // SAFETY: WM_UI_DOWNLOADED is only posted by update::download with this type.
                let result =
                    unsafe { super::take_posted::<std::result::Result<PathBuf, String>>(lparam) };
                ui.downloaded(hwnd, *result);
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                ui.fit(At::Here);
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                close(hwnd);
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                super::unregister(Which::Update, hwnd);
                None
            }
            _ => None,
        }
    }
}

fn close(hwnd: HWND) {
    super::unregister(Which::Update, hwnd);
    super::destroy(hwnd);
}
