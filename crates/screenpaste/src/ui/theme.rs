//! The light and dark palettes (C# `Theme.cs`), the UI fonts, and how the standard controls
//! are made to follow the palette: the immersive dark title bar, the "DarkMode_Explorer" /
//! "DarkMode_CFD" visual styles, `WM_CTLCOLOR*` colours, and check boxes painted by hand in
//! the dark theme (their themed text ignores the colour `WM_CTLCOLORSTATIC` sets).

use screenpaste_core::color::Color;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW, FW_BOLD, FW_SEMIBOLD, FillRect, HBRUSH,
    HDC, HFONT, HGDIOBJ, LOGFONTW, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    BP_CHECKBOX, CDDS_PREPAINT, CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT,
    CDRF_SKIPDEFAULT, COMBOBOXINFO, CloseThemeData, DrawThemeBackground, GetThemePartSize,
    NMCUSTOMDRAW, OpenThemeData, SetWindowTheme, TS_DRAW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, CB_GETCOMBOBOXINFO, GetWindowTextLengthW, GetWindowTextW, NONCLIENTMETRICSW,
    SPI_GETNONCLIENTMETRICS, SendMessageW, UISF_HIDEFOCUS, WM_GETFONT, WM_QUERYUISTATE,
};
use windows::core::{PCWSTR, w};

use crate::win;

/// The colours of the settings windows and dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub window: Color,
    pub text: Color,
    /// Hints: the text at 70% over the window (C# `Opacity = 0.7`).
    pub muted: Color,
    /// Text boxes, combo boxes and lists.
    pub control: Color,
    pub accent: Color,
    /// A shortcut used twice, an area off the screen.
    pub warning: Color,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        let window = if dark {
            Color::from_rgb(0x2A, 0x2A, 0x2A)
        } else {
            Color::from_rgb(0xFA, 0xFA, 0xFA)
        };
        let text = if dark {
            Color::WHITE
        } else {
            Color::from_rgb(0x20, 0x20, 0x20)
        };
        Palette {
            dark,
            window,
            text,
            muted: mix(window, text, 0.7),
            control: if dark {
                Color::from_rgb(0x3A, 0x3A, 0x3A)
            } else {
                Color::WHITE
            },
            accent: Color::from_rgb(0x3D, 0xA9, 0xFC),
            warning: if dark {
                Color::from_rgb(0xFF, 0xB0, 0x40)
            } else {
                Color::from_rgb(0xB0, 0x50, 0x00)
            },
        }
    }

    /// The palette for the `Theme` setting: "Light", "Dark", or the OS apps theme.
    pub fn for_setting(setting: &str) -> Palette {
        let dark = match setting.trim().to_ascii_lowercase().as_str() {
            "light" => false,
            "dark" => true,
            _ => win::system_prefers_dark(),
        };
        Palette::new(dark)
    }
}

/// `over` blended onto `under` at `amount` (0..=1), opaque.
pub fn mix(under: Color, over: Color, amount: f64) -> Color {
    let t = amount.clamp(0.0, 1.0);
    let ch = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    Color::from_rgb(
        ch(under.r, over.r),
        ch(under.g, over.g),
        ch(under.b, over.b),
    )
}

pub fn colorref(c: Color) -> COLORREF {
    COLORREF(c.to_colorref())
}

/// The two background brushes, freed with the window.
pub struct Brushes {
    pub window: HBRUSH,
    pub control: HBRUSH,
}

impl Brushes {
    pub fn new(palette: &Palette) -> Brushes {
        // SAFETY: creating solid brushes; they are deleted in Drop.
        unsafe {
            Brushes {
                window: CreateSolidBrush(colorref(palette.window)),
                control: CreateSolidBrush(colorref(palette.control)),
            }
        }
    }
}

impl Drop for Brushes {
    fn drop(&mut self) {
        // SAFETY: the brushes were created by this struct and are no longer selected anywhere.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.window.0));
            let _ = DeleteObject(HGDIOBJ(self.control.0));
        }
    }
}

/// The UI fonts at one DPI: the system message font and its variants.
pub struct Fonts {
    pub normal: HFONT,
    /// Section headers (C# 14 px bold over the 12 px body).
    pub header: HFONT,
    /// Group names in the key bindings window (semibold).
    pub group: HFONT,
    /// Hints and warnings (11 px).
    pub small: HFONT,
    /// The About window's name (22 px bold).
    pub title: HFONT,
    /// The colour picker's hex field.
    pub mono: HFONT,
}

impl Fonts {
    pub fn new(dpi: u32) -> Fonts {
        let base = message_font(dpi);
        let scaled = |num: i32, weight: i32| {
            let mut lf = base;
            lf.lfHeight = (base.lfHeight * num + 6) / 12;
            if weight != 0 {
                lf.lfWeight = weight;
            }
            create_font(&lf)
        };
        let mut mono = base;
        let face: Vec<u16> = "Consolas".encode_utf16().collect();
        mono.lfFaceName = [0; 32];
        mono.lfFaceName[..face.len()].copy_from_slice(&face);
        Fonts {
            normal: create_font(&base),
            header: scaled(14, FW_BOLD.0 as i32),
            group: scaled(12, FW_SEMIBOLD.0 as i32),
            small: scaled(11, 0),
            title: scaled(22, FW_BOLD.0 as i32),
            mono: create_font(&mono),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [
            self.normal,
            self.header,
            self.group,
            self.small,
            self.title,
            self.mono,
        ] {
            // SAFETY: each font was created by Fonts::new; the controls using it are gone
            // or have been given the next set first.
            unsafe {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    }
}

/// The system message font scaled to `dpi`; Segoe UI 9 pt when it cannot be read.
fn message_font(dpi: u32) -> LOGFONTW {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: the buffer is a sized NONCLIENTMETRICSW.
    let ok = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as _),
            0,
            dpi,
        )
        .is_ok()
    };
    if ok {
        return metrics.lfMessageFont;
    }
    let mut lf = LOGFONTW {
        lfHeight: -(12 * dpi as i32 / 96),
        ..Default::default()
    };
    let face: Vec<u16> = "Segoe UI".encode_utf16().collect();
    lf.lfFaceName[..face.len()].copy_from_slice(&face);
    lf
}

fn create_font(lf: &LOGFONTW) -> HFONT {
    // SAFETY: lf is a valid LOGFONTW; the font is deleted by Fonts::drop.
    unsafe { CreateFontIndirectW(lf) }
}

/// Which dark visual style a control takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Buttons, check boxes, scroll bars.
    Explorer,
    /// Text boxes and combo boxes (the common file dialog's dark style).
    Cfd,
    /// Left as it is.
    Plain,
}

/// Give `hwnd` the dark or the default visual style.
pub fn style_control(hwnd: HWND, look: Look, dark: bool) {
    let app = match (look, dark) {
        (Look::Plain, _) => return,
        (_, false) => PCWSTR::null(),
        (Look::Explorer, true) => w!("DarkMode_Explorer"),
        (Look::Cfd, true) => w!("DarkMode_CFD"),
    };
    // SAFETY: setting the visual style of our own control; a failure leaves it as it was.
    unsafe {
        let _ = SetWindowTheme(hwnd, app, PCWSTR::null());
    }
    if look == Look::Cfd {
        // A drop-down list's scroll bar follows the list window's own style.
        let mut info = COMBOBOXINFO {
            cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: CB_GETCOMBOBOXINFO fills a sized struct (other classes ignore it).
        let is_combo = unsafe {
            SendMessageW(
                hwnd,
                CB_GETCOMBOBOXINFO,
                Some(WPARAM(0)),
                Some(LPARAM(&mut info as *mut _ as isize)),
            )
            .0 != 0
        };
        if is_combo && !info.hwndList.is_invalid() {
            style_control(info.hwndList, Look::Explorer, dark);
        }
    }
}

/// The text of a window.
pub fn window_text(hwnd: HWND) -> Vec<u16> {
    // SAFETY: the buffer is one longer than the reported length.
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        buf.truncate(n);
        buf
    }
}

/// A check box painted for the dark theme (`NM_CUSTOMDRAW`): the dark style's box, then its
/// text in the palette's colour.
pub fn paint_check(nmcd: &NMCUSTOMDRAW, palette: &Palette, background: HBRUSH) -> LRESULT {
    if nmcd.dwDrawStage != CDDS_PREPAINT {
        return LRESULT(CDRF_DODEFAULT as isize);
    }
    let hwnd = nmcd.hdr.hwndFrom;
    let hdc = nmcd.hdc;
    let state = nmcd.uItemState.0;
    let disabled = state & CDIS_DISABLED.0 != 0;
    // SAFETY: painting into the DC the control handed us for this draw stage.
    unsafe {
        FillRect(hdc, &nmcd.rc, background);
        let checked = SendMessageW(hwnd, BM_GETCHECK, None, None).0 == 1;
        let glyph = draw_check_glyph(hwnd, hdc, nmcd.rc, checked, state);

        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut text = window_text(hwnd);
        let mut text_rect = RECT {
            left: glyph.right + (4 * dpi as i32) / 96,
            ..nmcd.rc
        };
        let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as _);
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(
            hdc,
            colorref(if disabled {
                palette.muted
            } else {
                palette.text
            }),
        );
        let flags = DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX;
        DrawTextW(hdc, &mut text, &mut text_rect, flags);
        let ui_state = SendMessageW(hwnd, WM_QUERYUISTATE, None, None).0 as u32;
        if state & CDIS_FOCUS.0 != 0 && ui_state & UISF_HIDEFOCUS == 0 {
            let mut focus = text_rect;
            DrawTextW(hdc, &mut text, &mut focus, flags | DT_CALCRECT);
            let height = focus.bottom - focus.top;
            focus.top = text_rect.top + (text_rect.bottom - text_rect.top - height) / 2;
            focus.bottom = focus.top + height;
            focus.left -= 1;
            focus.right += 1;
            let _ = DrawFocusRect(hdc, &focus);
        }
        SelectObject(hdc, old);
    }
    LRESULT(CDRF_SKIPDEFAULT as isize)
}

/// The box of a check box at the left of `rc`, vertically centred; returns where it went.
///
/// # Safety
/// `hdc` must be the control's paint DC for the current draw stage.
unsafe fn draw_check_glyph(hwnd: HWND, hdc: HDC, rc: RECT, checked: bool, state: u32) -> RECT {
    // CBS_UNCHECKEDNORMAL = 1 .. CBS_CHECKEDDISABLED = 8: normal, hot, pressed, disabled.
    let offset = if state & CDIS_DISABLED.0 != 0 {
        3
    } else if state & CDIS_SELECTED.0 != 0 {
        2
    } else if state & CDIS_HOT.0 != 0 {
        1
    } else {
        0
    };
    let state_id = if checked { 5 } else { 1 } + offset;
    // SAFETY: per the caller; the theme handle is closed before returning.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let fallback = 13 * dpi / 96;
        let theme = OpenThemeData(Some(hwnd), w!("Button"));
        let size = if theme.is_invalid() {
            None
        } else {
            GetThemePartSize(theme, Some(hdc), BP_CHECKBOX.0, state_id, None, TS_DRAW).ok()
        };
        let (cx, cy) = size.map_or((fallback, fallback), |s| (s.cx, s.cy));
        let top = rc.top + (rc.bottom - rc.top - cy) / 2;
        let glyph = RECT {
            left: rc.left,
            top,
            right: rc.left + cx,
            bottom: top + cy,
        };
        if !theme.is_invalid() {
            let _ = DrawThemeBackground(theme, hdc, BP_CHECKBOX.0, state_id, &glyph, None);
            let _ = CloseThemeData(theme);
        }
        glyph
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_blends_per_channel() {
        let c = mix(Color::BLACK, Color::WHITE, 0.7);
        assert_eq!(c, Color::from_rgb(179, 179, 179));
        assert_eq!(mix(Color::BLACK, Color::WHITE, 2.0), Color::WHITE);
    }

    #[test]
    fn palettes_follow_the_csharp_theme() {
        let dark = Palette::new(true);
        assert_eq!(dark.window, Color::from_rgb(0x2A, 0x2A, 0x2A));
        assert_eq!(dark.text, Color::WHITE);
        let light = Palette::new(false);
        assert_eq!(light.window, Color::from_rgb(0xFA, 0xFA, 0xFA));
        assert_eq!(light.warning, Color::from_rgb(0xB0, 0x50, 0x00));
        assert!(Palette::for_setting(" DARK ").dark);
        assert!(!Palette::for_setting("light").dark);
    }
}
