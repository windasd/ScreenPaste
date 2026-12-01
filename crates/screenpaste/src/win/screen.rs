//! The virtual desktop: its bounds, its monitors, the windows on it, and capturing it.

use screenpaste_core::geom::PixelRect;
use screenpaste_core::image::BgraImage;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetMonitorInfoW, HDC,
    HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetSystemMetrics,
    GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_EX_TOOLWINDOW,
    WS_VISIBLE,
};
use windows::core::BOOL;

/// Bounds of the whole virtual desktop, in physical pixels.
pub fn virtual_screen() -> PixelRect {
    // SAFETY: GetSystemMetrics has no preconditions.
    unsafe {
        PixelRect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    }
}

/// The cursor position in physical screen pixels.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: p is a valid out pointer.
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// One display: its bounds, its work area (without the taskbar) and its scale (1.0 = 96 dpi).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monitor {
    pub bounds: PixelRect,
    pub work: PixelRect,
    pub scale: f64,
}

fn rect_of(r: &RECT) -> PixelRect {
    PixelRect::from_ltrb(r.left, r.top, r.right, r.bottom)
}

fn monitor_info(h: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: info is sized; h comes from the system.
    unsafe {
        if !GetMonitorInfoW(h, &mut info).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some(Monitor {
            bounds: rect_of(&info.rcMonitor),
            work: rect_of(&info.rcWork),
            scale: dx as f64 / 96.0,
        })
    }
}

/// Every monitor.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: data is the &mut Vec passed below, alive for the enumeration.
        let list = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        if let Some(m) = monitor_info(h) {
            list.push(m);
        }
        BOOL(1)
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only touches `list` while EnumDisplayMonitors runs.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// The monitor at (or nearest to) a physical point.
pub fn monitor_at(x: i32, y: i32) -> Monitor {
    // SAFETY: MonitorFromPoint with DEFAULTTONEAREST always returns a monitor.
    let h = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    monitor_info(h).unwrap_or(Monitor {
        bounds: virtual_screen(),
        work: virtual_screen(),
        scale: 1.0,
    })
}

/// Grab `area` (physical screen pixels) as an opaque bitmap. CAPTUREBLT includes layered
/// windows (tooltips, menus, other apps' translucent windows).
pub fn capture(area: PixelRect) -> Option<BgraImage> {
    let (w, h) = (area.width.max(1), area.height.max(1));
    // SAFETY: standard GDI capture: every object created is selected out and deleted, and
    // the DIB's bits are read only while the bitmap is alive.
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let result = dib.and_then(|dib| {
            let old = SelectObject(mem, dib.into());
            let ok = BitBlt(
                mem,
                0,
                0,
                w,
                h,
                Some(screen),
                area.x,
                area.y,
                SRCCOPY | CAPTUREBLT,
            )
            .is_ok();
            let image = (ok && !bits.is_null()).then(|| {
                let len = w as usize * h as usize * 4;
                let pixels = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
                let mut img = BgraImage::from_pixels(w as u32, h as u32, pixels).expect("sized");
                img.make_opaque();
                img
            });
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            image
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}

/// A top-level window the capture can outline: its visible bounds (no drop shadow).
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedWindow {
    pub hwnd: isize,
    pub title: String,
    pub bounds: PixelRect,
}

/// The visible top-level windows, topmost first, skipping `exclude` (the overlay itself),
/// minimized, cloaked and tool windows.
pub fn enumerate_windows(exclude: Option<HWND>) -> Vec<DetectedWindow> {
    struct Ctx {
        exclude: isize,
        out: Vec<DetectedWindow>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: data is the &mut Ctx below, alive for the enumeration; hwnd is valid.
        unsafe {
            let ctx = &mut *(data.0 as *mut Ctx);
            if hwnd.0 as isize == ctx.exclude
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
            {
                return BOOL(1);
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if style & WS_VISIBLE.0 == 0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
                return BOOL(1);
            }
            let mut cloaked = 0i32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4).is_ok()
                && cloaked != 0
            {
                return BOOL(1);
            }
            let bounds = visible_bounds(hwnd);
            if bounds.is_empty() {
                return BOOL(1);
            }
            ctx.out.push(DetectedWindow {
                hwnd: hwnd.0 as isize,
                title: window_title(hwnd),
                bounds,
            });
            BOOL(1)
        }
    }
    let mut ctx = Ctx {
        exclude: exclude.map_or(0, |h| h.0 as isize),
        out: Vec::new(),
    };
    // SAFETY: the callback only touches ctx while EnumWindows runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.out
}

/// Every top-level window, topmost first (the z-order).
pub fn enumerate_top_level() -> Vec<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: data is the &mut Vec below, alive for the enumeration.
        let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        BOOL(1)
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: the callback only touches list while EnumWindows runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// DWM' + chr(39) + 's extended frame bounds (no shadow), else the window rect.
pub fn visible_bounds(hwnd: HWND) -> PixelRect {
    let mut r = RECT::default();
    // SAFETY: r is a valid out buffer of the size passed.
    unsafe {
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            return rect_of(&r);
        }
        let _ = GetWindowRect(hwnd, &mut r);
    }
    rect_of(&r)
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: buffer sized from GetWindowTextLengthW plus the terminator.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// The foreground window's visible bounds, if it has any.
pub fn foreground_window_bounds() -> Option<PixelRect> {
    // SAFETY: GetForegroundWindow has no preconditions.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let r = visible_bounds(hwnd);
    (!r.is_empty()).then_some(r)
}

/// The topmost detected window containing a physical point.
pub fn window_at(windows: &[DetectedWindow], x: i32, y: i32) -> Option<&DetectedWindow> {
    windows.iter().find(|w| w.bounds.contains(x, y))
}
