//! The form's message handling: control colours, the background, dark check boxes,
//! scrolling the body, focus kept across deactivation, theme changes, and DPI changes and
//! window placement.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetClipBox, HDC, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
    SetBkColor, SetTextColor,
};
use windows::Win32::UI::Controls::{NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, SetScrollInfo};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetScrollInfo, GetWindowLongPtrW, GetWindowRect, IsChild, SB_BOTTOM,
    SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO,
    SIF_PAGE, SIF_POS, SIF_RANGE, SIF_TRACKPOS, SPI_GETWHEELSCROLLLINES, SW_ERASE, SW_INVALIDATE,
    SW_SCROLLCHILDREN, SWP_NOACTIVATE, SWP_NOZORDER, ScrollWindowEx, SendMessageW, SetWindowPos,
    SystemParametersInfoW, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_COMMAND,
    WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_ERASEBKGND, WM_MOUSEWHEEL, WM_NOTIFY, WM_SETFONT, WM_SETTINGCHANGE, WM_VSCROLL,
};
use windows::core::PCWSTR;

use super::super::theme::{self, Brushes, Fonts, Look, Palette};
use super::super::{WM_UI_FOCUSED, WM_UI_THEME};
use super::{At, Form, Kind, Part, line_height};
use crate::app;
use crate::win;

impl Form {
    // ----------------------------------------------------------------- scroll ---

    pub(super) fn update_scrollbar(&self) {
        let Some(body) = self.body else {
            return;
        };
        let info = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMin: 0,
            nMax: (self.content - 1).max(0),
            nPage: self.viewport.max(0) as u32,
            nPos: self.scroll,
            ..Default::default()
        };
        // SAFETY: setting the scroll bar of our own body window.
        unsafe {
            SetScrollInfo(body, SB_VERT, &info, true);
        }
    }

    pub fn scroll_to(&mut self, y: i32) {
        let Some(body) = self.body else {
            return;
        };
        let y = y.clamp(0, (self.content - self.viewport).max(0));
        if y == self.scroll {
            return;
        }
        let dy = self.scroll - y;
        self.scroll = y;
        self.update_scrollbar();
        // SAFETY: scrolling our own body window and its children.
        unsafe {
            ScrollWindowEx(
                body,
                0,
                dy,
                None,
                None,
                None,
                None,
                SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE,
            );
        }
    }

    fn on_vscroll(&mut self, code: u32) {
        let line = self.px(20.0);
        let page = (self.viewport * 9 / 10).max(line);
        let target = match code {
            c if c == SB_LINEUP.0 as u32 => self.scroll - line,
            c if c == SB_LINEDOWN.0 as u32 => self.scroll + line,
            c if c == SB_PAGEUP.0 as u32 => self.scroll - page,
            c if c == SB_PAGEDOWN.0 as u32 => self.scroll + page,
            c if c == SB_TOP.0 as u32 => 0,
            c if c == SB_BOTTOM.0 as u32 => self.content,
            c if c == SB_THUMBTRACK.0 as u32 || c == 4 /* SB_THUMBPOSITION */ => {
                self.track_pos()
            }
            _ => return,
        };
        self.scroll_to(target);
    }

    fn track_pos(&self) -> i32 {
        let Some(body) = self.body else {
            return self.scroll;
        };
        let mut info = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_TRACKPOS,
            ..Default::default()
        };
        // SAFETY: reading the scroll bar of our own body window.
        match unsafe { GetScrollInfo(body, SB_VERT, &mut info) } {
            Ok(()) => info.nTrackPos,
            Err(_) => self.scroll,
        }
    }

    fn on_wheel(&mut self, wparam: WPARAM) {
        let delta = (wparam.0 >> 16) as u16 as i16 as i32;
        let mut lines = 3u32;
        // SAFETY: reading one UINT system parameter.
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some(&mut lines as *mut _ as _),
                Default::default(),
            );
        }
        let step = self.px(16.0) * lines.clamp(1, 20) as i32;
        self.scroll_to(self.scroll - delta * step / 120);
    }

    /// Scroll a body control that took the focus into view.
    fn ensure_visible(&mut self, hwnd: HWND) {
        let in_body = self
            .controls
            .iter()
            .any(|c| c.hwnd == hwnd && c.part == Part::Body);
        if self.body.is_none() || !in_body {
            return;
        }
        let Some(r) = self.placed.get(&(hwnd.0 as isize)).copied() else {
            return;
        };
        let margin = self.px(8.0);
        if r.y - margin < self.scroll {
            self.scroll_to(r.y - margin);
        } else if r.bottom() + margin > self.scroll + self.viewport {
            self.scroll_to(r.bottom() + margin - self.viewport);
        }
    }

    // ---------------------------------------------------------------- messages ---

    /// The messages every form handles: colours, background, dark check boxes, scrolling,
    /// focus kept across deactivation, and theme changes. `None` for the rest.
    pub fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN | WM_CTLCOLORSTATIC
            | WM_CTLCOLORDLG => Some(self.ctl_color(msg, HDC(wparam.0 as _), HWND(lparam.0 as _))),
            WM_ERASEBKGND => {
                let hdc = HDC(wparam.0 as _);
                let mut rc = RECT::default();
                // SAFETY: filling the area the DC needs erased.
                unsafe {
                    GetClipBox(hdc, &mut rc);
                    FillRect(hdc, &rc, self.brushes.window);
                }
                Some(LRESULT(1))
            }
            WM_NOTIFY => self.on_notify(lparam),
            WM_VSCROLL if lparam.0 == 0 && self.body.is_some() => {
                self.on_vscroll((wparam.0 & 0xFFFF) as u32);
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL if self.body.is_some() => {
                self.on_wheel(wparam);
                Some(LRESULT(0))
            }
            WM_COMMAND => {
                self.on_focus_notification(wparam, lparam);
                None
            }
            WM_ACTIVATE => self.on_activate(wparam),
            WM_SETTINGCHANGE => {
                if is_color_set_change(lparam) {
                    self.refresh_theme();
                }
                None
            }
            m if m == WM_UI_THEME => {
                self.refresh_theme();
                Some(LRESULT(0))
            }
            m if m == WM_UI_FOCUSED => {
                self.ensure_visible(HWND(wparam.0 as _));
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn ctl_color(&self, msg: u32, hdc: HDC, child: HWND) -> LRESULT {
        let p = &self.palette;
        let kind = self.kind_of(child);
        let field = msg == WM_CTLCOLOREDIT
            || msg == WM_CTLCOLORLISTBOX
            || matches!(kind, Some(Kind::Edit | Kind::KeyBox | Kind::Notes));
        let fg = if self.flagged.contains(&(child.0 as isize)) {
            p.warning
        } else {
            match kind {
                Some(Kind::Header | Kind::Title | Kind::Status) => p.accent,
                Some(Kind::Hint) => p.muted,
                Some(Kind::Warning) => p.warning,
                _ => p.text,
            }
        };
        let (bg, brush) = if field {
            (p.control, self.brushes.control)
        } else {
            (p.window, self.brushes.window)
        };
        // SAFETY: colouring the DC the control handed us.
        unsafe {
            SetTextColor(hdc, theme::colorref(fg));
            SetBkColor(hdc, theme::colorref(bg));
        }
        LRESULT(brush.0 as isize)
    }

    fn on_notify(&self, lparam: LPARAM) -> Option<LRESULT> {
        // SAFETY: WM_NOTIFY's lParam points to an NMHDR at least, valid for this message.
        let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
        if hdr.code != NM_CUSTOMDRAW || !self.palette.dark {
            return None;
        }
        if self.kind_of(hdr.hwndFrom) != Some(Kind::Check) {
            return None;
        }
        // SAFETY: a button's NM_CUSTOMDRAW carries an NMCUSTOMDRAW.
        let nmcd = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
        Some(theme::paint_check(nmcd, &self.palette, self.brushes.window))
    }

    fn on_focus_notification(&mut self, wparam: WPARAM, lparam: LPARAM) {
        const EN_SETFOCUS: u32 = 0x0100;
        const CBN_SETFOCUS: u32 = 3;
        const BN_SETFOCUS: u32 = 6;
        let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
        let child = HWND(lparam.0 as _);
        let gained = match self.kind_of(child) {
            Some(Kind::Edit | Kind::KeyBox | Kind::Notes) => code == EN_SETFOCUS,
            Some(Kind::Combo) => code == CBN_SETFOCUS,
            Some(Kind::Button | Kind::Check) => code == BN_SETFOCUS,
            _ => false,
        };
        if gained {
            self.ensure_visible(child);
        }
    }

    /// Like a dialog: the focused control is remembered when the window is left and given
    /// the focus back when it is activated again.
    fn on_activate(&mut self, wparam: WPARAM) -> Option<LRESULT> {
        let inactive = (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE;
        // SAFETY: focus queries and changes within our own window.
        unsafe {
            if inactive {
                let focus = GetFocus();
                if !focus.is_invalid() && IsChild(self.hwnd, focus).as_bool() {
                    self.last_focus = Some(focus);
                }
                return None;
            }
            match self.last_focus {
                Some(f) if IsChild(self.hwnd, f).as_bool() => {
                    let _ = SetFocus(Some(f));
                    Some(LRESULT(0))
                }
                _ => None,
            }
        }
    }

    /// Follow the theme setting again: colours, dark styles and the title bar.
    pub fn refresh_theme(&mut self) {
        let palette = Palette::for_setting(&app::settings().theme);
        if palette == self.palette {
            return;
        }
        self.palette = palette;
        self.brushes = Brushes::new(&palette);
        win::style_title_bar(self.hwnd, palette.dark);
        if let Some(body) = self.body {
            theme::style_control(body, Look::Explorer, palette.dark);
        }
        for c in &self.controls {
            theme::style_control(c.hwnd, c.kind.look(), palette.dark);
        }
        // SAFETY: repainting our own window and its children.
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
            );
        }
    }

    // -------------------------------------------------------------------- DPI ---

    /// `WM_DPICHANGED`: new fonts for every control, and the window where Windows
    /// suggests. The window lays itself out again after.
    pub fn dpi_changed(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let dpi = (wparam.0 & 0xFFFF) as u32;
        if dpi != 0 && dpi != self.dpi {
            self.dpi = dpi;
            let fonts = Fonts::new(dpi);
            for c in &self.controls {
                let font = c.kind.font(&fonts);
                // SAFETY: giving our own control the new font before the old one is freed.
                unsafe {
                    SendMessageW(
                        c.hwnd,
                        WM_SETFONT,
                        Some(WPARAM(font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
            if let Some(tip) = self.tooltip {
                // SAFETY: as above, for the tooltip window.
                unsafe {
                    SendMessageW(
                        tip,
                        WM_SETFONT,
                        Some(WPARAM(fonts.normal.0 as usize)),
                        Some(LPARAM(0)),
                    );
                }
            }
            self.fonts = fonts;
            self.line = line_height(self.hwnd, self.fonts.normal);
        }
        // SAFETY: WM_DPICHANGED's lParam points to the suggested window rectangle.
        let r = unsafe { *(lparam.0 as *const RECT) };
        // SAFETY: moving our own window where Windows suggests.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// The window size whose client area is `width` x `height`.
    pub fn window_size(&self, width: i32, height: i32) -> (i32, i32) {
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // SAFETY: reading our own styles and adjusting a local rectangle.
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32);
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32);
            let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, self.dpi);
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    /// Size the window to a client area of `width` x `height` (held to the work area of its
    /// monitor) and put it `at`.
    pub fn place(&self, width: i32, height: i32, at: At) {
        let (w, h) = self.window_size(width, height);
        let mut rc = RECT::default();
        // SAFETY: reading a window rectangle.
        unsafe {
            let of = match at {
                At::Over(owner) => owner,
                At::Screen | At::Here => self.hwnd,
            };
            let _ = GetWindowRect(of, &mut rc);
        }
        let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
        let work = crate::win::screen::monitor_at(cx, cy).work;
        let (w, h) = (w.min(work.width), h.min(work.height));
        let (x, y) = match at {
            At::Here => (rc.left, rc.top),
            At::Over(_) => (cx - w / 2, cy - h / 2),
            At::Screen => (
                work.x + (work.width - w) / 2,
                work.y + (work.height - h) / 2,
            ),
        };
        let x = x.clamp(work.x, work.right() - w);
        let y = y.clamp(work.y, work.bottom() - h);
        // SAFETY: moving our own window.
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// `WM_SETTINGCHANGE` for "ImmersiveColorSet": the OS light/dark theme changed.
fn is_color_set_change(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: WM_SETTINGCHANGE's lParam is a null-terminated string when not null.
    let text = unsafe { PCWSTR(lparam.0 as *const u16).to_string() };
    text.is_ok_and(|t| t == "ImmersiveColorSet")
}
