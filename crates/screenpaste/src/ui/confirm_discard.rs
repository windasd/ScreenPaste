//! "Discard this capture?" (C# `ConfirmDiscardDialog.cs`), asked when Esc leaves the editor
//! and, reworded, before a right-click throws the annotations away. It has a "don't ask
//! again" box, saved whatever the answer; Enter discards, Esc keeps editing.
//!
//! Modeless, so it can be asked from inside a window handler: [`ask`] returns at once and
//! the answer comes to a callback. Its owner is disabled while it is open, and it stays
//! above the topmost capture overlay.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED};
use windows::core::Result;

use super::controls::{self, IDCANCEL, IDOK};
use super::form::{At, Form, Part};
use super::{Frame, Which};
use crate::app;
use crate::win::window::{ClassSpec, Handler};

/// The wording; `None` keeps the capture's (C# defaults).
#[derive(Debug, Clone, Default)]
#[allow(dead_code)] // Built by the capture overlay, which is not wired to it yet.
pub struct Request {
    pub title: Option<String>,
    pub message: Option<String>,
    /// The discard button's label.
    pub confirm: Option<String>,
    /// Disabled while the dialog is open; the dialog is centred over it.
    pub owner: Option<HWND>,
}

/// Called once, outside any window handler: true to discard, false to keep editing.
pub type OnAnswer = Box<dyn FnOnce(bool)>;

const WIDTH: f64 = 400.0;
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.ConfirmDiscard");

/// Ask before throwing work away, unless the user opted out (`confirm_discard_edits` off:
/// the answer is "discard" at once). A dialog already open is brought to the front and
/// this ask is answered "keep".
#[allow(dead_code)] // Called by the capture overlay, which is not wired to it yet.
pub fn ask(request: Request, on_answer: OnAnswer) {
    if !app::settings().confirm_discard_edits {
        super::defer(move || on_answer(true));
        return;
    }
    if super::activate_existing(Which::ConfirmDiscard) {
        super::defer(move || on_answer(false));
        return;
    }
    if let Err((e, on_answer)) = try_ask(request, on_answer) {
        app::log_error(&format!("opening the discard dialog failed: {e}"));
        super::defer(move || on_answer(false));
    }
}

fn try_ask(
    request: Request,
    on_answer: OnAnswer,
) -> std::result::Result<(), (windows::core::Error, OnAnswer)> {
    let handler = Rc::new(RefCell::new(Confirm { ui: None }));
    let title = request
        .title
        .clone()
        .unwrap_or_else(|| loc::t("dlg.discardTitle"));
    let frame = Frame {
        class: &CLASS,
        title: &title,
        resizable: false,
        topmost: true,
        tool: true,
        owner: request.owner,
    };
    let hwnd = match super::create_frame(&frame, handler.clone()) {
        Ok(h) => h,
        Err(e) => return Err((e, on_answer)),
    };
    let ui = match Ui::controls(hwnd, &request) {
        Ok(parts) => Ui::new(parts, request.owner, on_answer),
        Err(e) => {
            super::destroy(hwnd);
            return Err((e, on_answer));
        }
    };
    let focus = ui.discard;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::ConfirmDiscard, hwnd);
    super::show(hwnd, Some(focus));
    if let Some(owner) = request.owner {
        // SAFETY: disabling the owner as a modal dialog would; re-enabled in `finish`.
        unsafe {
            let _ = EnableWindow(owner, false);
        }
    }
    Ok(())
}

struct Confirm {
    ui: Option<Ui>,
}

struct Ui {
    form: Form,
    message: HWND,
    dont_ask: HWND,
    discard: HWND,
    keep: HWND,
    owner: Option<HWND>,
    on_answer: Option<OnAnswer>,
}

type Parts = (Form, HWND, HWND, HWND, HWND);

impl Ui {
    fn controls(hwnd: HWND, request: &Request) -> Result<Parts> {
        let mut form = Form::new(hwnd, false)?;
        let text = request
            .message
            .clone()
            .unwrap_or_else(|| loc::t("dlg.discardMsg"));
        let message = form.label(Part::Body, &text)?;
        let dont_ask = form.check(Part::Body, &loc::t("dlg.dontAsk"), false)?;
        let confirm = request
            .confirm
            .clone()
            .unwrap_or_else(|| loc::t("dlg.discardYes"));
        let discard = form.button(Part::Body, &confirm, Some(IDOK))?;
        let keep = form.button(Part::Body, &loc::t("dlg.discardNo"), Some(IDCANCEL))?;
        Ok((form, message, dont_ask, discard, keep))
    }

    fn new(
        (form, message, dont_ask, discard, keep): Parts,
        owner: Option<HWND>,
        on_answer: OnAnswer,
    ) -> Ui {
        let mut ui = Ui {
            form,
            message,
            dont_ask,
            discard,
            keep,
            owner,
            on_answer: Some(on_answer),
        };
        ui.fit(match owner {
            Some(o) => At::Over(o),
            None => At::Screen,
        });
        ui
    }

    fn fit(&mut self, at: At) {
        let f = &self.form;
        let items = [
            f.text(self.message),
            f.space(14.0),
            f.row_w(None, 0.0, vec![f.natural(self.dont_ask)]),
            f.buttons(&[], &[self.discard, self.keep], 18.0),
        ];
        let width = f.px(WIDTH);
        let height = f.natural_height(&[], &items, &[], width);
        f.place(width, height, at);
        self.form.arrange(&[], &items, &[]);
    }

    /// Save "don't ask again", give the owner back its input, close, and answer.
    fn finish(&mut self, hwnd: HWND, discard: bool, destroy: bool) {
        let Some(on_answer) = self.on_answer.take() else {
            return;
        };
        if controls::is_checked(self.dont_ask) {
            app::update_settings(|s| s.confirm_discard_edits = false);
        }
        if let Some(owner) = self.owner {
            // SAFETY: re-enabling the owner before the dialog goes, so it is activated next.
            unsafe {
                let _ = EnableWindow(owner, true);
            }
        }
        super::unregister(Which::ConfirmDiscard, hwnd);
        if destroy {
            super::destroy(hwnd);
        }
        super::defer(move || on_answer(discard));
    }
}

impl Handler for Confirm {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => match super::command_of(wparam).0 {
                IDOK => ui.finish(hwnd, true, true),
                IDCANCEL => ui.finish(hwnd, false, true),
                _ => {}
            },
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                ui.fit(At::Here);
            }
            WM_CLOSE => ui.finish(hwnd, false, true),
            WM_DESTROY => ui.finish(hwnd, false, false),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
