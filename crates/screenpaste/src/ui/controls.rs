//! Creating the standard controls on a [`Form`] (labels, buttons, check boxes, combo boxes,
//! edit boxes, trackbars, links, tooltips) and reading or setting their values.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use screenpaste_core::geom::PixelRect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, ICC_BAR_CLASSES, ICC_LINK_CLASS, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, LM_GETIDEALSIZE, TBM_SETPAGESIZE, TBM_SETPOS,
    TBM_SETRANGEMAX, TBM_SETRANGEMIN, TOOLTIPS_CLASS, TRACKBAR_CLASS, TTF_IDISHWND, TTF_SUBCLASS,
    TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW, WC_LINK,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_NOTIFY, BS_PUSHBUTTON,
    CB_ADDSTRING, CB_GETCURSEL, CB_GETITEMHEIGHT, CB_INSERTSTRING, CB_RESETCONTENT, CB_SETCURSEL,
    CB_SETITEMHEIGHT, CBS_DROPDOWNLIST, CW_USEDEFAULT, CreateWindowExW, ES_AUTOHSCROLL,
    ES_MULTILINE, ES_READONLY, GetParent, HMENU, IsWindowVisible, SendMessageW, SetWindowTextW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORMSGBOX, WM_CTLCOLORSCROLLBAR, WM_CTLCOLORSTATIC, WM_DRAWITEM,
    WM_ERASEBKGND, WM_HSCROLL, WM_MOUSEWHEEL, WM_NOTIFY, WM_SETFONT, WM_SETREDRAW, WM_VSCROLL,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_TOPMOST, WS_POPUP,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

use super::form::{Form, Kind, Part};
use super::theme::{self, Look};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};

/// `IDOK` and `IDCANCEL`: the default and cancel buttons, as `IsDialogMessage` sends them.
pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;

const SS_NOPREFIX: u32 = 0x80;
const TBS_NOTICKS: u32 = 0x10;
const TBM_GETPOS: u32 = 0x0400;

/// Register the common control classes this module creates (once per process is enough;
/// repeating it is harmless).
pub fn init_common_controls() {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES | ICC_LINK_CLASS,
    };
    // SAFETY: a sized INITCOMMONCONTROLSEX.
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }
}

// --------------------------------------------------------------------------- body ---

const BODY_CLASS: ClassSpec = ClassSpec {
    app_icon: false,
    ..ClassSpec::new("ScreenPaste.FormBody")
};

/// The scrolling body of a form: a child window that hands its controls' notifications,
/// colours and scrolling to the window it is in, where the form handles them.
struct BodyForwarder {
    parent: HWND,
}

impl Handler for BodyForwarder {
    fn handle(&mut self, _: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let forward = matches!(
            msg,
            WM_COMMAND
                | WM_NOTIFY
                | WM_HSCROLL
                | WM_VSCROLL
                | WM_MOUSEWHEEL
                | WM_ERASEBKGND
                | WM_CTLCOLORMSGBOX
                | WM_CTLCOLOREDIT
                | WM_CTLCOLORLISTBOX
                | WM_CTLCOLORBTN
                | WM_CTLCOLORDLG
                | WM_CTLCOLORSCROLLBAR
                | WM_CTLCOLORSTATIC
                | WM_DRAWITEM
        ) || msg == super::WM_UI_KEYBOX;
        // SAFETY: passing the message on to our own top-level window.
        forward.then(|| unsafe { SendMessageW(self.parent, msg, Some(wparam), Some(lparam)) })
    }
}

pub(super) fn create_body(parent: HWND, dark: bool) -> Result<HWND> {
    let body = window::create(
        &CreateSpec {
            class: &BODY_CLASS,
            title: "",
            ex_style: WS_EX_CONTROLPARENT,
            style: WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_CLIPCHILDREN,
            bounds: PixelRect::new(0, 0, 0, 0),
            owner: Some(parent),
        },
        Rc::new(RefCell::new(BodyForwarder { parent })),
    )?;
    theme::style_control(body, Look::Explorer, dark);
    Ok(body)
}

// ----------------------------------------------------------------------- creation ---

impl Form {
    /// Create a child control of `class` and give it its font and theme.
    pub fn create(
        &mut self,
        part: Part,
        kind: Kind,
        class: PCWSTR,
        text: &str,
        (style, ex_style): (u32, WINDOW_EX_STYLE),
        id: Option<i32>,
    ) -> Result<HWND> {
        let id = id.unwrap_or_else(|| {
            self.next_id += 1;
            self.next_id
        });
        let parent = self.parent_of(part);
        // SAFETY: creating a child of our own window; the strings outlive the call.
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class,
                &HSTRING::from(text),
                WINDOW_STYLE(WS_CHILD.0 | style),
                0,
                0,
                0,
                0,
                Some(parent),
                Some(HMENU(id as isize as *mut c_void)),
                Some(window::instance()),
                None,
            )?
        };
        self.add_control(hwnd, kind, part);
        Ok(hwnd)
    }

    /// Static text of `kind` (a label, header, hint, warning ...); it wraps.
    pub fn static_text(&mut self, part: Part, kind: Kind, text: &str) -> Result<HWND> {
        self.create(
            part,
            kind,
            w!("STATIC"),
            text,
            (SS_NOPREFIX, WINDOW_EX_STYLE(0)),
            None,
        )
    }

    pub fn label(&mut self, part: Part, text: &str) -> Result<HWND> {
        self.static_text(part, Kind::Label, text)
    }

    /// A push button; `id` is [`IDOK`] for the default button or [`IDCANCEL`].
    pub fn button(&mut self, part: Part, text: &str, id: Option<i32>) -> Result<HWND> {
        let style = if id == Some(IDOK) {
            BS_DEFPUSHBUTTON
        } else {
            BS_PUSHBUTTON
        };
        let style = style as u32 | BS_NOTIFY as u32 | WS_TABSTOP.0;
        self.create(
            part,
            Kind::Button,
            w!("BUTTON"),
            text,
            (style, WINDOW_EX_STYLE(0)),
            id,
        )
    }

    pub fn check(&mut self, part: Part, text: &str, checked: bool) -> Result<HWND> {
        let style = BS_AUTOCHECKBOX as u32 | BS_NOTIFY as u32 | WS_TABSTOP.0;
        let hwnd = self.create(
            part,
            Kind::Check,
            w!("BUTTON"),
            text,
            (style, WINDOW_EX_STYLE(0)),
            None,
        )?;
        set_checked(hwnd, checked);
        Ok(hwnd)
    }

    /// A drop-down list of `items` with `selected` chosen.
    pub fn combo(&mut self, part: Part, items: &[String], selected: usize) -> Result<HWND> {
        let style = CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | WS_TABSTOP.0;
        let hwnd = self.create(
            part,
            Kind::Combo,
            w!("COMBOBOX"),
            "",
            (style, WINDOW_EX_STYLE(0)),
            None,
        )?;
        set_combo_items(hwnd, items);
        set_combo_index(hwnd, selected);
        Ok(hwnd)
    }

    pub fn edit(&mut self, part: Part, text: &str) -> Result<HWND> {
        let style = ES_AUTOHSCROLL as u32 | WS_TABSTOP.0;
        self.create(
            part,
            Kind::Edit,
            w!("EDIT"),
            text,
            (style, WS_EX_CLIENTEDGE),
            None,
        )
    }

    /// A read-only field that reads keys; `keys.rs` makes it take them.
    pub fn key_box(&mut self, part: Part) -> Result<HWND> {
        let style = ES_AUTOHSCROLL as u32 | ES_READONLY as u32 | WS_TABSTOP.0;
        self.create(
            part,
            Kind::KeyBox,
            w!("EDIT"),
            "",
            (style, WS_EX_CLIENTEDGE),
            None,
        )
    }

    /// Read-only text that scrolls (release notes); `\n` line breaks are kept.
    pub fn notes(&mut self, part: Part, text: &str) -> Result<HWND> {
        let style = ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL.0;
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        self.create(
            part,
            Kind::Notes,
            w!("EDIT"),
            &text,
            (style, WS_EX_CLIENTEDGE),
            None,
        )
    }

    /// A horizontal trackbar over `min..=max`, at `pos`.
    pub fn slider(&mut self, part: Part, min: i32, max: i32, pos: i32) -> Result<HWND> {
        let style = TBS_NOTICKS | WS_TABSTOP.0;
        let hwnd = self.create(
            part,
            Kind::Slider,
            TRACKBAR_CLASS,
            "",
            (style, WINDOW_EX_STYLE(0)),
            None,
        )?;
        // SAFETY: configuring our own trackbar.
        unsafe {
            SendMessageW(
                hwnd,
                TBM_SETRANGEMIN,
                Some(WPARAM(0)),
                Some(LPARAM(min as isize)),
            );
            SendMessageW(
                hwnd,
                TBM_SETRANGEMAX,
                Some(WPARAM(1)),
                Some(LPARAM(max as isize)),
            );
            SendMessageW(hwnd, TBM_SETPAGESIZE, Some(WPARAM(0)), Some(LPARAM(5)));
        }
        set_slider_pos(hwnd, pos);
        Ok(hwnd)
    }

    /// A SysLink: `markup` holds `<a href="...">text</a>`.
    pub fn link(&mut self, part: Part, markup: &str) -> Result<HWND> {
        self.create(
            part,
            Kind::Link,
            WC_LINK,
            markup,
            (WS_TABSTOP.0, WINDOW_EX_STYLE(0)),
            None,
        )
    }

    /// A tooltip for `tool` (made on first use).
    pub fn tooltip(&mut self, tool: HWND, text: &str) -> Result<()> {
        let tip = match self.tooltip {
            Some(t) => t,
            None => {
                // SAFETY: creating a tooltip window owned by our window.
                let t = unsafe {
                    CreateWindowExW(
                        WS_EX_TOPMOST,
                        TOOLTIPS_CLASS,
                        PCWSTR::null(),
                        WINDOW_STYLE(WS_POPUP.0 | TTS_ALWAYSTIP | TTS_NOPREFIX),
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        Some(self.hwnd),
                        None,
                        Some(window::instance()),
                        None,
                    )?
                };
                // SAFETY: configuring our own tooltip window.
                unsafe {
                    SendMessageW(t, TTM_SETMAXTIPWIDTH, Some(WPARAM(0)), Some(LPARAM(400)));
                    SendMessageW(
                        t,
                        WM_SETFONT,
                        Some(WPARAM(self.fonts.normal.0 as usize)),
                        Some(LPARAM(0)),
                    );
                }
                self.tooltip = Some(t);
                t
            }
        };
        let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the tool's parent is the window holding it; the tooltip copies the text.
        unsafe {
            let info = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                hwnd: GetParent(tool).unwrap_or(self.hwnd),
                uId: tool.0 as usize,
                lpszText: PWSTR(wide.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(
                tip,
                TTM_ADDTOOLW,
                Some(WPARAM(0)),
                Some(LPARAM(&info as *const _ as isize)),
            );
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------- values ---

pub fn text(hwnd: HWND) -> String {
    String::from_utf16_lossy(&theme::window_text(hwnd))
}

/// Change a visible control without letting it repaint at once: a control repaints itself
/// during the change and asks its parent for its colours (`WM_CTLCOLOR*`, `NM_CUSTOMDRAW`)
/// with a sent message, which the parent's handler (usually the one making the change) would
/// not see. The repaint is left to the message loop instead.
fn quietly(hwnd: HWND, change: impl FnOnce()) {
    // SAFETY: plain messages to our own control; WM_SETREDRAW is turned back on before
    // returning, and only for a visible control (it sets WS_VISIBLE when it does).
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            change();
            return;
        }
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
        change();
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

pub fn set_text(hwnd: HWND, text: &str) {
    // SAFETY: setting the text of our own control.
    quietly(hwnd, || unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(text));
    });
}

pub fn is_checked(hwnd: HWND) -> bool {
    // SAFETY: querying our own check box.
    unsafe { SendMessageW(hwnd, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize }
}

pub fn set_checked(hwnd: HWND, checked: bool) {
    let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
    // SAFETY: setting our own check box.
    quietly(hwnd, || unsafe {
        SendMessageW(hwnd, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None);
    });
}

pub fn set_combo_items(hwnd: HWND, items: &[String]) {
    // SAFETY: filling our own combo box; each string outlives its message.
    quietly(hwnd, || unsafe {
        SendMessageW(hwnd, CB_RESETCONTENT, None, None);
        for item in items {
            let text = HSTRING::from(item.as_str());
            SendMessageW(
                hwnd,
                CB_ADDSTRING,
                None,
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
    });
}

/// Make a combo box's selection field `height` px tall (when it is not already).
pub(super) fn set_field_height(hwnd: HWND, height: i32) {
    let height = height.max(1) as isize;
    // SAFETY: querying and sizing our own combo box's selection field (wParam -1).
    unsafe {
        let now = SendMessageW(hwnd, CB_GETITEMHEIGHT, Some(WPARAM(usize::MAX)), None).0;
        if now != height {
            quietly(hwnd, || {
                SendMessageW(
                    hwnd,
                    CB_SETITEMHEIGHT,
                    Some(WPARAM(usize::MAX)),
                    Some(LPARAM(height)),
                );
            });
        }
    }
}

/// The chosen item, or `None`.
pub fn combo_index(hwnd: HWND) -> Option<usize> {
    // SAFETY: querying our own combo box.
    let i = unsafe { SendMessageW(hwnd, CB_GETCURSEL, None, None).0 };
    usize::try_from(i).ok()
}

pub fn set_combo_index(hwnd: HWND, index: usize) {
    // SAFETY: selecting in our own combo box (no CBN_SELCHANGE is sent).
    quietly(hwnd, || unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, Some(WPARAM(index)), None);
    });
}

pub fn slider_pos(hwnd: HWND) -> i32 {
    // SAFETY: querying our own trackbar.
    unsafe { SendMessageW(hwnd, TBM_GETPOS, None, None).0 as i32 }
}

pub fn set_slider_pos(hwnd: HWND, pos: i32) {
    // SAFETY: moving our own trackbar's thumb (no notification is sent).
    quietly(hwnd, || unsafe {
        SendMessageW(
            hwnd,
            TBM_SETPOS,
            Some(WPARAM(1)),
            Some(LPARAM(pos as isize)),
        );
    });
}

pub fn enable(hwnd: HWND, enabled: bool) {
    // SAFETY: enabling or disabling our own control.
    quietly(hwnd, || unsafe {
        let _ = EnableWindow(hwnd, enabled);
    });
}

pub fn is_enabled(hwnd: HWND) -> bool {
    // SAFETY: querying a window state.
    unsafe { IsWindowEnabled(hwnd).as_bool() }
}

pub fn invalidate(hwnd: HWND) {
    // SAFETY: repainting our own control.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// A SysLink's size when at most `max` wide.
pub(super) fn link_size(hwnd: HWND, max: i32) -> (i32, i32) {
    let mut size = SIZE::default();
    // SAFETY: LM_GETIDEALSIZE fills the SIZE for the given width.
    let h = unsafe {
        SendMessageW(
            hwnd,
            LM_GETIDEALSIZE,
            Some(WPARAM(max.max(1) as usize)),
            Some(LPARAM(&mut size as *mut _ as isize)),
        )
        .0 as i32
    };
    (size.cx.min(max), h.max(size.cy))
}

/// A drop-down list whose items carry values (C# `ValueCombo`: `ComboBoxItem.Tag`).
pub struct Choice<T> {
    pub hwnd: HWND,
    values: Vec<T>,
}

impl<T: PartialEq> Choice<T> {
    /// The items as `(value, text)`; the first one `is_selected` accepts is chosen (the
    /// first item when none is).
    pub fn new(
        form: &mut Form,
        part: Part,
        items: Vec<(T, String)>,
        is_selected: impl Fn(&T) -> bool,
    ) -> Result<Choice<T>> {
        let selected = items.iter().position(|(v, _)| is_selected(v)).unwrap_or(0);
        let texts: Vec<String> = items.iter().map(|(_, t)| t.clone()).collect();
        let hwnd = form.combo(part, &texts, selected)?;
        Ok(Choice {
            hwnd,
            values: items.into_iter().map(|(v, _)| v).collect(),
        })
    }

    /// The chosen value.
    pub fn value(&self) -> Option<&T> {
        combo_index(self.hwnd).and_then(|i| self.values.get(i))
    }

    /// Choose `value` (nothing is sent to the window).
    pub fn select(&self, value: &T) {
        self.select_by(|v| v == value);
    }

    /// Choose the first value `matches` accepts; false when none does.
    pub fn select_by(&self, matches: impl Fn(&T) -> bool) -> bool {
        match self.values.iter().position(matches) {
            Some(i) => {
                set_combo_index(self.hwnd, i);
                true
            }
            None => false,
        }
    }

    /// Add an item at the top (a saved font that is not installed).
    pub fn insert_first(&mut self, value: T, text: &str) {
        let wide = HSTRING::from(text);
        let hwnd = self.hwnd;
        // SAFETY: inserting into our own combo box; the string outlives the message.
        quietly(hwnd, || unsafe {
            SendMessageW(
                hwnd,
                CB_INSERTSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        });
        self.values.insert(0, value);
    }
}
