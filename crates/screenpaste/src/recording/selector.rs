//! The region selector (C# `RegionSelectorWindow`): a topmost Direct2D window over the whole
//! virtual desktop showing a frozen screenshot, dimmed except for the area being framed.
//! Hovering outlines the window under the cursor and a plain click picks it; dragging frames
//! a rectangle; Esc or a right-click cancels.
//!
//! The choice goes to the flow as `RecordingCommand::RegionChosen`, posted exactly once,
//! whether the window closes itself or is destroyed from outside (a display change).
//! Selector-local coordinates are physical pixels with the virtual desktop's top-left at the
//! origin.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::Key;
use screenpaste_core::recording::region::selection_region;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, HTCLIENT, IDC_CROSS, LoadCursorW, SW_SHOW, SetCursor, SetForegroundWindow,
    ShowWindow, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SIZE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::RecordingCommand;
use crate::app::{self, AppCommand};
use crate::gfx::bitmap_of;
use crate::gfx::paint::{Font, Painter, measure_text};
use crate::gfx::surface::Surface;
use crate::win::screen::{self, DetectedWindow};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler, point_of};

/// A press that moves less than this (either axis) is a click (C# `> 3`).
const CLICK_SLOP: f64 = 3.0;
const ACCENT: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);
const MASK: Color = Color::from_argb(0x73, 0, 0, 0);
const LABEL_BACK: Color = Color::from_argb(0xCC, 0x20, 0x20, 0x20);
/// Hint text size and its distance from the monitor's top, in DIPs.
const HINT_FONT_DIP: f64 = 13.0;
const HINT_TOP_DIP: f64 = 40.0;
const LABEL_FONT_DIP: f64 = 12.0;

const CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.RecordRegion")
};

struct Selector {
    hwnd: HWND,
    /// The virtual desktop in screen pixels (the window covers exactly this).
    screen: PixelRect,
    shot: BgraImage,
    /// Top-level windows, in selector-local pixels, topmost first.
    windows: Vec<DetectedWindow>,
    /// The monitor the hint is centred on (local pixels) and its scale.
    hint_monitor: Rect,
    scale: f64,
    cursor: Point,
    /// Where the left button went down, while it is held.
    press: Option<Point>,
    dragging: bool,
    hover: Option<Rect>,
    /// The choice has been posted.
    done: bool,
    surface: Option<Surface>,
    shot_bitmap: Option<(u64, ID2D1Bitmap)>,
}

/// Freeze the screen and open the selector over it.
pub(super) fn open() -> Result<HWND, String> {
    let screen = screen::virtual_screen();
    let shot = screen::capture(screen).ok_or_else(|| "screen capture failed".to_owned())?;
    let windows = screen::enumerate_windows(None)
        .into_iter()
        .map(|w| DetectedWindow {
            bounds: PixelRect::new(
                w.bounds.x - screen.x,
                w.bounds.y - screen.y,
                w.bounds.width,
                w.bounds.height,
            ),
            ..w
        })
        .collect();
    let (cx, cy) = screen::cursor_pos();
    let monitor = screen::monitor_at(cx, cy);
    let selector = Rc::new(RefCell::new(Selector {
        hwnd: HWND::default(),
        screen,
        shot,
        windows,
        hint_monitor: Rect::new(
            (monitor.bounds.x - screen.x) as f64,
            (monitor.bounds.y - screen.y) as f64,
            monitor.bounds.width as f64,
            monitor.bounds.height as f64,
        ),
        scale: monitor.scale,
        cursor: Point::new((cx - screen.x) as f64, (cy - screen.y) as f64),
        press: None,
        dragging: false,
        hover: None,
        done: false,
        surface: None,
        shot_bitmap: None,
    }));
    let hwnd = window::create(
        &CreateSpec {
            class: &CLASS,
            title: "ScreenPaste",
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            bounds: screen,
            owner: None,
        },
        selector.clone(),
    )
    .map_err(|e| e.message())?;
    {
        let mut s = selector.borrow_mut();
        s.hwnd = hwnd;
        s.surface = Some(Surface::new(hwnd));
        s.update_hover();
    }
    // SAFETY: showing and focusing our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(hwnd)
}

/// Bring the selector to the front (the record hotkey pressed again while it is open).
pub(super) fn activate(hwnd: HWND) {
    // SAFETY: activating our own window.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Close the selector without a choice (its WM_DESTROY reports the cancel).
pub(super) fn cancel(hwnd: HWND) {
    // SAFETY: destroying our own window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

impl Selector {
    fn full(&self) -> Rect {
        Rect::new(
            0.0,
            0.0,
            self.screen.width as f64,
            self.screen.height as f64,
        )
    }

    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Post the choice once, then close.
    fn finish(&mut self, region: Option<PixelRect>) {
        self.report(region);
        // SAFETY: destroying our own window; nested messages fall to DefWindowProc.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn report(&mut self, region: Option<PixelRect>) {
        if !self.done {
            self.done = true;
            app::post(AppCommand::Recording(RecordingCommand::RegionChosen(
                region,
            )));
        }
    }

    /// The window under the cursor, clipped to the desktop.
    fn update_hover(&mut self) {
        let (x, y) = (self.cursor.x as i32, self.cursor.y as i32);
        let full = self.full();
        self.hover = screen::window_at(&self.windows, x, y)
            .map(|w| w.bounds.to_rect().intersect(&full))
            .filter(|r| !r.is_empty());
    }

    /// What is lit: the rectangle being dragged, else the hovered window.
    fn lit(&self) -> Option<Rect> {
        match (self.press, self.dragging) {
            (Some(start), true) => {
                Some(Rect::from_points(start, self.cursor).intersect(&self.full()))
            }
            _ => self.hover,
        }
    }

    fn on_mouse_move(&mut self, p: Point) {
        self.cursor = p;
        match self.press {
            Some(start) => {
                let moved =
                    (p.x - start.x).abs() > CLICK_SLOP || (p.y - start.y).abs() > CLICK_SLOP;
                self.dragging |= moved;
            }
            None => self.update_hover(),
        }
        self.invalidate();
    }

    fn on_left_down(&mut self, p: Point) {
        self.cursor = p;
        self.press = Some(p);
        self.dragging = false;
        // SAFETY: capturing the mouse for our own window.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    fn on_left_up(&mut self, p: Point) {
        self.cursor = p;
        let Some(start) = self.press.take() else {
            return;
        };
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let chosen = if self.dragging {
            Some(Rect::from_points(start, p).intersect(&self.full()))
        } else {
            // A plain click picks the hovered window; on empty space it does nothing.
            self.hover
        };
        self.dragging = false;
        match chosen.and_then(|r| selection_region(&r, &self.screen)) {
            Some(region) => self.finish(Some(region)),
            // Too small: a stray click. Keep selecting.
            None => {
                self.update_hover();
                self.invalidate();
            }
        }
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        if let Some(mut surface) = self.surface.take() {
            surface.draw(Color::BLACK, |painter, generation| {
                self.render(painter, generation)
            });
            self.surface = Some(surface);
        }
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    fn render(&mut self, p: &Painter, generation: u64) {
        let full = self.full();
        if let Some(bmp) = self.shot_bitmap(p, generation) {
            p.bitmap(&bmp, full, None, 1.0, false);
        }
        match self.lit().filter(|r| !r.is_empty()) {
            Some(lit) => {
                mask_around(p, &full, &lit);
                if self.dragging {
                    p.stroke_rect(lit.inflate(1.0, 1.0), ACCENT, 2.0);
                } else {
                    // The hovered window: dashed, like the screenshot overlay's detection.
                    p.dashed_rect(lit, ACCENT);
                }
                self.size_label(p, &lit);
            }
            None => p.fill_rect(full, MASK),
        }
        self.hint(p);
    }

    /// The screenshot as a bitmap of the current render target, uploaded once per target.
    fn shot_bitmap(&mut self, p: &Painter, generation: u64) -> Option<ID2D1Bitmap> {
        if let Some((g, bmp)) = &self.shot_bitmap {
            if *g == generation {
                return Some(bmp.clone());
            }
        }
        let bmp = bitmap_of(p.target(), &self.shot).ok()?;
        self.shot_bitmap = Some((generation, bmp.clone()));
        Some(bmp)
    }

    /// "W × H" above the lit area's top-left, or inside it when there is no room above.
    fn size_label(&self, p: &Painter, lit: &Rect) {
        let text = format!("{} × {}", lit.width.round(), lit.height.round());
        let font = Font::ui(LABEL_FONT_DIP * self.scale);
        let size = measure_text(&text, &font);
        let (w, h) = (
            size.width + 12.0 * self.scale,
            size.height + 4.0 * self.scale,
        );
        let y = if lit.top() - h - 2.0 >= 0.0 {
            lit.top() - h - 2.0
        } else {
            lit.top() + 4.0
        };
        let x = lit.left().clamp(0.0, (self.full().width - w).max(0.0));
        let r = Rect::new(x, y, w, h);
        p.fill_rect(r, LABEL_BACK);
        p.text_centered(&text, r, &font, Color::WHITE);
    }

    /// "Drag to select the recording area" centred near the top of the cursor's monitor.
    fn hint(&self, p: &Painter) {
        let text = loc::t("rec.selectHint");
        let font = Font::ui(HINT_FONT_DIP * self.scale);
        let size = measure_text(&text, &font);
        let (w, h) = (
            size.width + 28.0 * self.scale,
            size.height + 12.0 * self.scale,
        );
        let m = self.hint_monitor;
        let r = Rect::new(
            m.x + (m.width - w) / 2.0,
            m.y + HINT_TOP_DIP * self.scale,
            w,
            h,
        );
        p.fill_rect(r, LABEL_BACK);
        p.text_centered(&text, r, &font, Color::WHITE);
    }
}

/// Darken everything but `lit`.
fn mask_around(p: &Painter, full: &Rect, lit: &Rect) {
    let l = lit.intersect(full);
    if l.is_empty() {
        p.fill_rect(*full, MASK);
        return;
    }
    p.fill_rect(Rect::new(0.0, 0.0, full.width, l.top()), MASK);
    p.fill_rect(
        Rect::new(0.0, l.bottom(), full.width, full.height - l.bottom()),
        MASK,
    );
    p.fill_rect(Rect::new(0.0, l.top(), l.left(), l.height), MASK);
    p.fill_rect(
        Rect::new(l.right(), l.top(), full.width - l.right(), l.height),
        MASK,
    );
}

impl Handler for Selector {
    fn handle(&mut self, _hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let local = || {
            let (x, y) = point_of(lparam);
            Point::new(x as f64, y as f64)
        };
        match msg {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SIZE => {
                if let Some(s) = &mut self.surface {
                    s.resize();
                }
            }
            WM_SETCURSOR if (lparam.0 as u32 & 0xFFFF) == HTCLIENT => {
                // SAFETY: the system cross cursor.
                unsafe {
                    if let Ok(c) = LoadCursorW(None, IDC_CROSS) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_MOUSEMOVE => self.on_mouse_move(local()),
            WM_LBUTTONDOWN => self.on_left_down(local()),
            WM_LBUTTONUP => self.on_left_up(local()),
            WM_RBUTTONUP => self.finish(None),
            // Capture taken away mid-press (Alt+Tab, a system dialog): the press is over.
            // Our own ReleaseCapture's notice is nested and never gets here.
            WM_CAPTURECHANGED => {
                if self.press.take().is_some() {
                    self.dragging = false;
                    self.update_hover();
                    self.invalidate();
                }
            }
            // The frozen backdrop no longer matches the screen (C# subscribes to
            // DisplaySettingsChanged itself); the app hears of it too, either cancel wins.
            WM_DISPLAYCHANGE => self.finish(None),
            WM_KEYDOWN if Key::from_vk(wparam.0 as u32) == Key::Escape => self.finish(None),
            // The selector always covers the whole desktop: ignore the suggested rect.
            WM_DPICHANGED => return Some(LRESULT(0)),
            // Destroyed from outside (a display change): that is a cancel.
            WM_DESTROY => self.report(None),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
