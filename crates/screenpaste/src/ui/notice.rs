//! A short themed message with an OK button, modeless (the C# app used a message box, e.g.
//! "ScreenPaste is up to date"; a message box would be a modal loop).

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED};
use windows::core::Result;

use super::controls::{IDCANCEL, IDOK};
use super::form::{At, Form, Part};
use super::{Frame, Which};
use crate::app;
use crate::win::window::{ClassSpec, Handler};

const WIDTH: f64 = 360.0;
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Notice");

/// Show `text` (replacing a notice still open).
pub fn show(text: &str) {
    if let Some(old) = super::existing(Which::Notice) {
        close(old);
    }
    if let Err(e) = try_show(text) {
        app::log_error(&format!("showing a notice failed: {e}"));
    }
}

fn try_show(text: &str) -> Result<()> {
    let handler = Rc::new(RefCell::new(Notice { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: "ScreenPaste",
            resizable: false,
            topmost: false,
            tool: false,
            owner: None,
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd, text) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.ok;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::Notice, hwnd);
    super::show(hwnd, Some(focus));
    Ok(())
}

struct Notice {
    ui: Option<Ui>,
}

struct Ui {
    form: Form,
    text: HWND,
    ok: HWND,
}

impl Ui {
    fn build(hwnd: HWND, text: &str) -> Result<Ui> {
        let mut form = Form::new(hwnd, false)?;
        let text = form.label(Part::Body, text)?;
        let ok = form.button(
            Part::Body,
            &screenpaste_core::settings::loc::t("common.ok"),
            Some(IDOK),
        )?;
        let mut ui = Ui { form, text, ok };
        ui.fit(At::Screen);
        Ok(ui)
    }

    fn fit(&mut self, at: At) {
        let items = [
            self.form.text(self.text),
            self.form.buttons(&[], &[self.ok], 16.0),
        ];
        let width = self.form.px(WIDTH);
        let height = self.form.natural_height(&[], &items, &[], width);
        self.form.place(width, height, at);
        self.form.arrange(&[], &items, &[]);
    }
}

impl Handler for Notice {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (id, _) = super::command_of(wparam);
                if id == IDOK || id == IDCANCEL {
                    close(hwnd);
                }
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
                super::unregister(Which::Notice, hwnd);
                None
            }
            _ => None,
        }
    }
}

fn close(hwnd: HWND) {
    super::unregister(Which::Notice, hwnd);
    super::destroy(hwnd);
}
