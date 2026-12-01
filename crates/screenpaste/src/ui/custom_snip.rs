//! Snipaste's custom snip (Shift+F1; C# `CustomSnipDialog.cs`): the area to snip as left,
//! top, width and height in physical screen px, filled in with the last snip's area (or the
//! monitor under the cursor), and a delay in seconds. Snip checks the request
//! ([`CustomSnipRequest::validate`]), saves the delay and asks the app to start the capture
//! with that area once the delay is over.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::capture::custom_snip_request::CustomSnipRequest;
use screenpaste_core::geom::PixelRect;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
};
use windows::core::Result;

use super::controls::{self, IDCANCEL, IDOK};
use super::form::{At, Form, Kind, Part};
use super::{Frame, Which};
use crate::app::{self, AppCommand};
use crate::win::screen;
use crate::win::window::{ClassSpec, Handler};

const WIDTH: f64 = 340.0;
const FIELD_WIDTH: f64 = 90.0;
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.CustomSnip");

/// Open the dialog (or bring the open one to the front); `last_area` is the last snip's
/// area, for the "Last area" button.
pub fn open(last_area: Option<PixelRect>) {
    if super::activate_existing(Which::CustomSnip) {
        return;
    }
    if let Err(e) = try_open(last_area) {
        app::log_error(&format!("opening the custom snip dialog failed: {e}"));
    }
}

fn try_open(last_area: Option<PixelRect>) -> Result<()> {
    let handler = Rc::new(RefCell::new(CustomSnip { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &loc::t("custom.title"),
            resizable: false,
            topmost: true, // above the pins it may be meant to snip
            tool: false,
            owner: None,
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd, last_area) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.fields[0];
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::CustomSnip, hwnd);
    super::show(hwnd, Some(focus));
    select_all(focus);
    Ok(())
}

struct CustomSnip {
    ui: Option<Ui>,
}

struct Ui {
    form: Form,
    hint: HWND,
    labels: [HWND; 5],
    /// Left, top, width, height, delay.
    fields: [HWND; 5],
    error: HWND,
    error_shown: bool,
    last: HWND,
    snip: HWND,
    cancel: HWND,
    last_area: Option<PixelRect>,
}

impl Ui {
    fn build(hwnd: HWND, last_area: Option<PixelRect>) -> Result<Ui> {
        let mut form = Form::new(hwnd, false)?;
        let initial = last_area.unwrap_or_else(|| {
            let (x, y) = screen::cursor_pos();
            screen::monitor_at(x, y).bounds
        });
        let delay = CustomSnipRequest::clamp_delay(app::settings().snip_delay_seconds);
        let hint = form.static_text(Part::Body, Kind::Hint, &loc::t("custom.hint"))?;
        let keys = [
            "custom.left",
            "custom.top",
            "custom.width",
            "custom.height",
            "set.snipDelay",
        ];
        let values = [
            initial.x.to_string(),
            initial.y.to_string(),
            initial.width.to_string(),
            initial.height.to_string(),
            format_number(delay),
        ];
        let mut labels = [HWND::default(); 5];
        let mut fields = [HWND::default(); 5];
        for i in 0..5 {
            labels[i] = form.label(Part::Body, &loc::t(keys[i]))?;
            fields[i] = form.edit(Part::Body, &values[i])?;
        }
        let error = form.static_text(Part::Body, Kind::Warning, &loc::t("custom.invalid"))?;
        let last = form.button(Part::Body, &loc::t("custom.lastArea"), None)?;
        controls::enable(last, last_area.is_some());
        let snip = form.button(Part::Body, &loc::t("set.capture"), Some(IDOK))?;
        let cancel = form.button(Part::Body, &loc::t("common.cancel"), Some(IDCANCEL))?;
        let mut ui = Ui {
            form,
            hint,
            labels,
            fields,
            error,
            error_shown: false,
            last,
            snip,
            cancel,
            last_area,
        };
        ui.fit(At::Screen);
        Ok(ui)
    }

    fn fit(&mut self, at: At) {
        let f = &self.form;
        let mut items = vec![f.text(self.hint)];
        for (&label, &field) in self.labels.iter().zip(&self.fields) {
            items.push(f.row(Some(label), vec![f.fixed(field, FIELD_WIDTH)]));
        }
        if self.error_shown {
            items.push(f.text(self.error));
        }
        items.push(f.buttons(&[], &[self.last, self.snip, self.cancel], 16.0));
        let width = f.px(WIDTH);
        let height = f.natural_height(&[], &items, &[], width);
        f.place(width, height, at);
        self.form.arrange(&[], &items, &[]);
    }

    fn fill(&mut self, area: PixelRect) {
        let values = [area.x, area.y, area.width, area.height];
        for (&field, value) in self.fields.iter().zip(values) {
            controls::set_text(field, &value.to_string());
        }
        self.show_error(false);
    }

    fn show_error(&mut self, shown: bool) {
        if self.error_shown != shown {
            self.error_shown = shown;
            self.fit(At::Here);
        }
    }

    /// The checked request, or `None` when a field cannot be read or the area is off screen.
    fn request(&self) -> Option<CustomSnipRequest> {
        let int = |i: usize| parse_int(&controls::text(self.fields[i]));
        let area = PixelRect::new(int(0)?, int(1)?, int(2)?, int(3)?);
        let delay = parse_seconds(&controls::text(self.fields[4]))?;
        CustomSnipRequest::validate(area, delay, screen::virtual_screen())
    }

    fn snip(&mut self, hwnd: HWND) {
        let Some(request) = self.request() else {
            self.show_error(true);
            return;
        };
        close(hwnd);
        app::update_settings(|s| s.snip_delay_seconds = request.delay_seconds);
        app::post(AppCommand::DelayedCapture {
            seconds: request.delay_seconds,
            preset: Some(request.region),
        });
    }
}

fn select_all(edit: HWND) {
    // SAFETY: selecting the text of our own edit box.
    unsafe {
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

/// A whole number of pixels (invariant culture, as C# read them).
fn parse_int(text: &str) -> Option<i32> {
    text.trim().parse().ok()
}

/// Seconds as typed: "" is none, and either decimal separator is read (the user's own or
/// the invariant one, as C# tried both).
fn parse_seconds(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0.0);
    }
    text.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// "3", "2.5", "0.25" (C# `ToString("0.##")`).
pub(super) fn format_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Handler for CustomSnip {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (id, _) = super::command_of(wparam);
                if id == IDOK {
                    ui.snip(hwnd);
                } else if id == IDCANCEL {
                    close(hwnd);
                } else if HWND(lparam.0 as _) == ui.last {
                    if let Some(area) = ui.last_area {
                        ui.fill(area);
                    }
                }
            }
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                ui.fit(At::Here);
            }
            WM_CLOSE => close(hwnd),
            WM_DESTROY => {
                super::unregister(Which::CustomSnip, hwnd);
                return None;
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn close(hwnd: HWND) {
    super::unregister(Which::CustomSnip, hwnd);
    super::destroy(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_back_as_written() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(2.5), "2.5");
        assert_eq!(format_number(0.25), "0.25");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(parse_seconds("2.5"), Some(2.5));
        assert_eq!(parse_seconds("2,5"), Some(2.5));
        assert_eq!(parse_seconds(""), Some(0.0));
        assert_eq!(parse_seconds("soon"), None);
        assert_eq!(parse_seconds("NaN"), None);
    }

    #[test]
    fn pixels_are_whole_numbers() {
        assert_eq!(parse_int(" -1920 "), Some(-1920));
        assert_eq!(parse_int("10.5"), None);
        assert_eq!(parse_int(""), None);
    }
}
