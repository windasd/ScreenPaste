//! The text tool's font family list (C# `_fontCombo` over `Fonts.SystemFontFamilies`): a
//! standard Win32 drop-down list, a child of the editor window placed over the options row
//! while the text tool is chosen. Its choice arrives as `WM_COMMAND` / `CBN_SELCHANGE`.

use screenpaste_core::geom::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::DirectWrite::IDWriteFontCollection;
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DeleteObject, FW_NORMAL,
    HFONT, OUT_DEFAULT_PRECIS,
};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::WindowsAndMessaging::{
    CB_ADDSTRING, CB_ERR, CB_FINDSTRINGEXACT, CB_GETCURSEL, CB_GETLBTEXT, CB_GETLBTEXTLEN,
    CB_SETCURSEL, CBS_DROPDOWNLIST, CBS_HASSTRINGS, CBS_SORT, CreateWindowExW, DestroyWindow,
    HMENU, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT, WS_CHILD, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::{HSTRING, w};

use crate::gfx::dwrite;
use crate::win::window;

/// The control's id in `WM_COMMAND`.
pub(super) const CONTROL_ID: u16 = 1001;
/// How tall the opened list gets, in DIPs.
const DROP_HEIGHT_DIP: f64 = 320.0;
/// The control's text size, in DIPs.
const FONT_DIP: f64 = 12.0;

pub(super) struct FontCombo {
    hwnd: HWND,
    font: HFONT,
    scale: f64,
}

/// Every installed font family by its English (else first) name.
fn system_families() -> Vec<String> {
    let mut names = Vec::new();
    let Ok(factory) = dwrite() else {
        return names;
    };
    let mut collection: Option<IDWriteFontCollection> = None;
    // SAFETY: plain DirectWrite queries on objects that live for this function; the name
    // buffers are sized from the reported lengths.
    unsafe {
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return names;
        }
        let Some(collection) = collection else {
            return names;
        };
        for i in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(i) else {
                continue;
            };
            let Ok(strings) = family.GetFamilyNames() else {
                continue;
            };
            let mut index = 0u32;
            let mut exists = windows::core::BOOL(0);
            let found = strings
                .FindLocaleName(w!("en-us"), &mut index, &mut exists)
                .is_ok()
                && exists.as_bool();
            if !found {
                index = 0;
            }
            let Ok(len) = strings.GetStringLength(index) else {
                continue;
            };
            let mut buf = vec![0u16; len as usize + 1];
            if strings.GetString(index, &mut buf).is_ok() {
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
    }
    names
}

impl FontCombo {
    /// Create the (hidden) list under `parent`, filled and showing `current`.
    pub fn create(parent: HWND, scale: f64, dark: bool, current: &str) -> Option<FontCombo> {
        let style = WINDOW_STYLE(
            WS_CHILD.0
                | WS_VSCROLL.0
                | WS_TABSTOP.0
                | CBS_DROPDOWNLIST as u32
                | CBS_SORT as u32
                | CBS_HASSTRINGS as u32,
        );
        // SAFETY: creating a standard control as our window's child, and a GDI font that
        // `Drop` deletes after the control is gone.
        let (hwnd, font) = unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("COMBOBOX"),
                w!(""),
                style,
                0,
                0,
                10,
                10,
                Some(parent),
                Some(HMENU(CONTROL_ID as usize as *mut _)),
                Some(window::instance()),
                None,
            )
            .ok()?;
            let font = CreateFontW(
                -((FONT_DIP * scale).round() as i32),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            if dark {
                let _ = SetWindowTheme(hwnd, w!("DarkMode_CFD"), None);
            }
            (hwnd, font)
        };
        let combo = FontCombo { hwnd, font, scale };
        for name in system_families() {
            combo.add(&name);
        }
        combo.select(current);
        Some(combo)
    }

    fn add(&self, name: &str) -> i32 {
        let text = HSTRING::from(name);
        // SAFETY: the string outlives the synchronous message, which copies it.
        unsafe {
            SendMessageW(
                self.hwnd,
                CB_ADDSTRING,
                None,
                Some(LPARAM(text.as_ptr() as isize)),
            )
            .0 as i32
        }
    }

    /// Show `family` as chosen, adding it when it is not installed (C# set `Text` then).
    pub fn select(&self, family: &str) {
        let text = HSTRING::from(family);
        // SAFETY: as in `add`.
        let mut index = unsafe {
            SendMessageW(
                self.hwnd,
                CB_FINDSTRINGEXACT,
                Some(WPARAM(usize::MAX)),
                Some(LPARAM(text.as_ptr() as isize)),
            )
            .0 as i32
        };
        if index == CB_ERR {
            index = self.add(family);
        }
        if index >= 0 {
            // SAFETY: selecting an item of our own control.
            unsafe {
                SendMessageW(self.hwnd, CB_SETCURSEL, Some(WPARAM(index as usize)), None);
            }
        }
    }

    /// The chosen family.
    pub fn selection(&self) -> Option<String> {
        // SAFETY: reading our own control; the buffer is sized from the reported length.
        unsafe {
            let index = SendMessageW(self.hwnd, CB_GETCURSEL, None, None).0;
            if index < 0 {
                return None;
            }
            let len = SendMessageW(
                self.hwnd,
                CB_GETLBTEXTLEN,
                Some(WPARAM(index as usize)),
                None,
            )
            .0;
            if len < 0 {
                return None;
            }
            let mut buf = vec![0u16; len as usize + 1];
            SendMessageW(
                self.hwnd,
                CB_GETLBTEXT,
                Some(WPARAM(index as usize)),
                Some(LPARAM(buf.as_mut_ptr() as isize)),
            );
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// Put the list over `rect` (client px) and show it, or hide it for `None`.
    pub fn place(&self, rect: Option<Rect>) {
        // SAFETY: moving and showing our own child control.
        unsafe {
            match rect {
                Some(r) => {
                    let drop = (DROP_HEIGHT_DIP * self.scale).round() as i32;
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        r.x.round() as i32,
                        r.y.round() as i32,
                        r.width.round() as i32,
                        drop,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                }
                None => {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
        }
    }
}

impl Drop for FontCombo {
    fn drop(&mut self) {
        // SAFETY: destroying our own control (a no-op when the parent already took it with
        // it), then the font it used.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
        }
    }
}
