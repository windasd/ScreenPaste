//! The About window (C# `AboutWindow.cs`): name, version, tagline, and the links to the
//! repository and to Ko-fi.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::{NM_CLICK, NM_RETURN, NMHDR, NMLINK};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_NOTIFY,
};
use windows::core::Result;

use super::controls::{IDCANCEL, IDOK};
use super::form::{At, Form, Kind, Part};
use super::{Frame, Which};
use crate::app;
use crate::win::{self, window::ClassSpec, window::Handler};

const REPO_URL: &str = "https://github.com/taida957789/ScreenPaste";
const KOFI_URL: &str = "https://ko-fi.com/M6T122R1AH";
const WIDTH: f64 = 360.0;

const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.About");

/// Open the About window, or bring the open one to the front.
pub fn open() {
    if super::activate_existing(Which::About) {
        return;
    }
    if let Err(e) = try_open() {
        app::log_error(&format!("opening the About window failed: {e}"));
    }
}

fn try_open() -> Result<()> {
    let handler = Rc::new(RefCell::new(AboutWindow { ui: None }));
    let title = loc::t("tray.about").trim_end_matches('…').to_owned();
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &title,
            resizable: false,
            topmost: false,
            tool: false,
            owner: None,
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.ok;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::About, hwnd);
    super::show(hwnd, Some(focus));
    Ok(())
}

struct AboutWindow {
    ui: Option<Ui>,
}

struct Ui {
    form: Form,
    name: HWND,
    version: HWND,
    tagline: HWND,
    repo: HWND,
    support: HWND,
    ok: HWND,
}

impl Ui {
    fn build(hwnd: HWND) -> Result<Ui> {
        let mut form = Form::new(hwnd, false)?;
        let name = form.static_text(Part::Body, Kind::Title, "ScreenPaste")?;
        let version = form.static_text(
            Part::Body,
            Kind::Hint,
            &format!("{} {}", loc::t("about.version"), env!("CARGO_PKG_VERSION")),
        )?;
        let tagline = form.label(Part::Body, &loc::t("about.tagline"))?;
        let repo = form.link(Part::Body, &link_markup(&loc::t("about.repo"), REPO_URL))?;
        let support = form.link(Part::Body, &link_markup(&loc::t("about.support"), KOFI_URL))?;
        let ok = form.button(Part::Body, &loc::t("common.ok"), Some(IDOK))?;
        let mut ui = Ui {
            form,
            name,
            version,
            tagline,
            repo,
            support,
            ok,
        };
        ui.fit(At::Screen);
        Ok(ui)
    }

    fn fit(&mut self, at: At) {
        let f = &self.form;
        let items = [
            f.text_spaced(self.name, 0.0, 2.0),
            f.text_spaced(self.version, 0.0, 10.0),
            f.text_spaced(self.tagline, 0.0, 12.0),
            f.text_spaced(self.repo, 2.0, 2.0),
            f.text_spaced(self.support, 2.0, 2.0),
            f.buttons(&[], &[self.ok], 16.0),
        ];
        let width = f.px(WIDTH);
        let height = f.natural_height(&[], &items, &[], width);
        f.place(width, height, at);
        self.form.arrange(&[], &items, &[]);
    }
}

/// "Label: <a href=url>url</a>" for a SysLink (C# `LinkLine`).
fn link_markup(label: &str, url: &str) -> String {
    format!("{label}：<a href=\"{url}\">{url}</a>")
}

impl Handler for AboutWindow {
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
            WM_NOTIFY => {
                // SAFETY: WM_NOTIFY's lParam points to an NMHDR.
                let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
                if hdr.code == NM_CLICK || hdr.code == NM_RETURN {
                    // SAFETY: a SysLink's click carries an NMLINK.
                    let link = unsafe { &*(lparam.0 as *const NMLINK) };
                    let end = link.item.szUrl.iter().position(|&c| c == 0).unwrap_or(0);
                    win::shell_open(&String::from_utf16_lossy(&link.item.szUrl[..end]));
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
                super::unregister(Which::About, hwnd);
                None
            }
            _ => None,
        }
    }
}

fn close(hwnd: HWND) {
    super::unregister(Which::About, hwnd);
    super::destroy(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_syslink_markup() {
        assert_eq!(
            link_markup("Repo", "https://x.test"),
            "Repo：<a href=\"https://x.test\">https://x.test</a>"
        );
    }
}
