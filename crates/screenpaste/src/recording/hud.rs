//! The on-screen recording indicator (C# `RecordingHud`): a red frame around the recorded
//! region and a small bar (red dot, elapsed time, Stop) docked just outside it. Both sit
//! outside the recorded rectangle, so neither is captured.
//!
//! The frame is a window shaped to a ring (`SetWindowRgn`): its middle is not part of the
//! window, so the recorded app stays clickable through it, while the ring itself can be
//! dragged to move the region mid-recording. Neither window takes focus.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{PixelRect, Point, Rect};
use screenpaste_core::recording::hud_layout::{
    BAR_BACK, BAR_BORDER, BAR_GAP_DIP, BUTTON_FONT_DIP, BarLayout, FRAME_BORDER_DIP, RECORD_RED,
    TIME_FONT_DIP, bar_layout, dip_px,
};
use screenpaste_core::recording::region::{bar_origin, dragged_region, frame_bounds, pack_origin};
use screenpaste_core::recording::timing::elapsed_label;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
    EndPaint, FillRect, HRGN, InvalidateRect, PAINTSTRUCT, RGN_DIFF, SetWindowRgn,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetClientRect, GetWindowRect, HTCLIENT, HWND_TOPMOST, IDC_HAND, IDC_SIZEALL,
    KillTimer, LoadCursorW, MA_NOACTIVATE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
    SetCursor, SetTimer, SetWindowPos, ShowWindow, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use super::RecordingCommand;
use crate::app::{self, AppCommand};
use crate::gfx::paint::{Font, measure_text};
use crate::gfx::surface::Surface;
use crate::win::screen;
use crate::win::window::{self, ClassSpec, CreateSpec, Handler, point_of};

/// The elapsed time refreshes four times a second (C# `DispatcherTimer` 250 ms).
const TICK_MS: u32 = 250;
const TICK_ID: usize = 1;
/// The widest elapsed time the bar is sized for.
const TIME_SAMPLE: &str = "00:00";
/// The Stop button's corner radius, in DIPs.
const BUTTON_RADIUS_DIP: f64 = 3.0;

const FRAME_CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.RecordFrame")
};
const BAR_CLASS: ClassSpec = ClassSpec::new("ScreenPaste.RecordBar");

/// The two HUD windows of a running recording.
pub(super) struct Hud {
    frame: HWND,
    bar: HWND,
}

impl Hud {
    pub(super) fn close(self) {
        // SAFETY: destroying our own windows; their handlers post nothing on destroy.
        unsafe {
            let _ = DestroyWindow(self.frame);
            let _ = DestroyWindow(self.bar);
        }
    }
}

fn place(
    hwnd: HWND,
    r: PixelRect,
    flags: windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS,
) {
    // SAFETY: moving our own window; it stays topmost and is never activated.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.x,
            r.y,
            r.width,
            r.height,
            flags | SWP_NOACTIVATE,
        );
    }
}

fn invalidate(hwnd: HWND) {
    // SAFETY: invalidating our own window.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Show the HUD around `region` (screen px); dragging the frame updates `origin`.
pub(super) fn open(region: PixelRect, origin: Arc<AtomicU64>) -> Result<Hud, String> {
    let screen = screen::virtual_screen();
    let scale = screen::monitor_at(region.x + region.width / 2, region.y + region.height / 2).scale;
    let border = dip_px(FRAME_BORDER_DIP, scale);
    let gap = dip_px(BAR_GAP_DIP, scale);
    let label = loc::t("rec.stop");
    let layout = bar_layout(
        scale,
        measure_text(TIME_SAMPLE, &Font::ui(TIME_FONT_DIP * scale)),
        measure_text(&label, &Font::ui(BUTTON_FONT_DIP * scale)),
    );
    let bar_size = (layout.width, layout.height);
    let (bx, by) = bar_origin(&region, bar_size, gap, &screen);

    let bar_state = Rc::new(RefCell::new(Bar {
        hwnd: HWND::default(),
        surface: None,
        layout,
        scale,
        label,
        started: Instant::now(),
        pressed: false,
    }));
    let bar = window::create(
        &CreateSpec {
            class: &BAR_CLASS,
            title: "ScreenPaste",
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            style: WS_POPUP,
            bounds: PixelRect::new(bx, by, layout.width, layout.height),
            owner: None,
        },
        bar_state.clone(),
    )
    .map_err(|e| e.message())?;
    {
        let mut b = bar_state.borrow_mut();
        b.hwnd = bar;
        b.surface = Some(Surface::new(bar));
    }

    let frame_rect = frame_bounds(&region, border);
    let frame_state = Rc::new(RefCell::new(Frame {
        hwnd: HWND::default(),
        bar,
        bar_size,
        region,
        border,
        gap,
        screen,
        origin,
        drag: None,
    }));
    let frame = match window::create(
        &CreateSpec {
            class: &FRAME_CLASS,
            title: "ScreenPaste",
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            style: WS_POPUP,
            bounds: frame_rect,
            owner: None,
        },
        frame_state.clone(),
    ) {
        Ok(hwnd) => hwnd,
        Err(e) => {
            // SAFETY: destroying the bar created above.
            unsafe {
                let _ = DestroyWindow(bar);
            }
            return Err(e.message());
        }
    };
    frame_state.borrow_mut().hwnd = frame;

    shape_ring(frame, frame_rect.width, frame_rect.height, border);
    shape_pill(bar, &layout);
    // SAFETY: showing our own windows without activating them; the timer belongs to the bar.
    unsafe {
        let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
        SetTimer(Some(bar), TICK_ID, TICK_MS, None);
    }
    place(frame, frame_rect, Default::default());
    place(
        bar,
        PixelRect::new(bx, by, layout.width, layout.height),
        Default::default(),
    );
    Ok(Hud { frame, bar })
}

/// Clip `hwnd` (`w`×`h`) to a ring `border` wide: its middle stops being part of the window.
fn shape_ring(hwnd: HWND, w: i32, h: i32, border: i32) {
    // SAFETY: GDI regions created here; the inner one is deleted, the outer one belongs to
    // the window once SetWindowRgn succeeds (and is deleted when it fails).
    unsafe {
        let outer = CreateRectRgn(0, 0, w, h);
        let inner = CreateRectRgn(border, border, w - border, h - border);
        let _ = CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
        let _ = DeleteObject(inner.into());
        set_region(hwnd, outer);
    }
}

/// Round the bar into a pill.
fn shape_pill(hwnd: HWND, layout: &BarLayout) {
    let d = (layout.radius * 2.0).round() as i32;
    // SAFETY: as in `shape_ring`.
    unsafe {
        let pill = CreateRoundRectRgn(0, 0, layout.width + 1, layout.height + 1, d, d);
        set_region(hwnd, pill);
    }
}

/// Hand `region` to `hwnd`.
///
/// # Safety
/// `region` must be a region this caller owns; it is consumed.
unsafe fn set_region(hwnd: HWND, region: HRGN) {
    // SAFETY: per the contract; on failure the region is still ours to delete.
    unsafe {
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

/// The red ring: drag it to move the region.
struct Frame {
    hwnd: HWND,
    bar: HWND,
    bar_size: (i32, i32),
    region: PixelRect,
    border: i32,
    gap: i32,
    screen: PixelRect,
    origin: Arc<AtomicU64>,
    /// The cursor (screen px) and the region when the drag began.
    drag: Option<((i32, i32), PixelRect)>,
}

impl Frame {
    fn paint(&self) {
        let mut ps = PAINTSTRUCT::default();
        let mut client = RECT::default();
        // SAFETY: painting our own window inside BeginPaint/EndPaint; the brush is deleted.
        unsafe {
            let hdc = BeginPaint(self.hwnd, &mut ps);
            let _ = GetClientRect(self.hwnd, &mut client);
            let c = RECORD_RED;
            let brush = CreateSolidBrush(COLORREF(
                c.r as u32 | (c.g as u32) << 8 | (c.b as u32) << 16,
            ));
            FillRect(hdc, &client, brush);
            let _ = DeleteObject(brush.into());
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    fn drag_to(&mut self, cursor: (i32, i32)) {
        let Some((start_cursor, start_region)) = self.drag else {
            return;
        };
        let moved = dragged_region(&start_region, start_cursor, cursor, &self.screen);
        if moved == self.region {
            return;
        }
        self.region = moved;
        self.origin
            .store(pack_origin(moved.x, moved.y), Ordering::Release);
        place(self.hwnd, frame_bounds(&moved, self.border), SWP_NOSIZE);
        let (x, y) = bar_origin(&moved, self.bar_size, self.gap, &self.screen);
        let (w, h) = self.bar_size;
        place(self.bar, PixelRect::new(x, y, w, h), SWP_NOSIZE);
    }
}

impl Handler for Frame {
    fn handle(
        &mut self,
        _hwnd: HWND,
        msg: u32,
        _wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_SETCURSOR if (lparam.0 as u32 & 0xFFFF) == HTCLIENT => {
                // SAFETY: the system move cursor.
                unsafe {
                    if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN => {
                // Screen coordinates: the window moves under the cursor while dragging.
                self.drag = Some((screen::cursor_pos(), self.region));
                // SAFETY: capturing the mouse for our own window.
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_MOUSEMOVE => self.drag_to(screen::cursor_pos()),
            WM_LBUTTONUP => {
                self.drag = None;
                // SAFETY: releasing our own capture.
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => self.drag = None,
            // Keep the physical size when dragged onto a monitor of another scale.
            WM_DPICHANGED => {}
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// The pill with the elapsed time and the Stop button.
struct Bar {
    hwnd: HWND,
    surface: Option<Surface>,
    layout: BarLayout,
    scale: f64,
    label: String,
    started: Instant,
    /// The button is held down.
    pressed: bool,
}

impl Bar {
    /// The cursor in bar-local pixels.
    fn cursor(&self) -> Point {
        let (x, y) = screen::cursor_pos();
        let mut r = RECT::default();
        // SAFETY: r is a valid out pointer for our own window.
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        Point::new((x - r.left) as f64, (y - r.top) as f64)
    }

    fn on_button(&self, p: Point) -> bool {
        self.layout.button.contains(p)
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        if let Some(mut surface) = self.surface.take() {
            let l = self.layout;
            let full = Rect::new(0.0, 0.0, l.width as f64, l.height as f64);
            let time = elapsed_label(self.started.elapsed());
            let time_font = Font::ui(TIME_FONT_DIP * self.scale);
            let button_font = Font::ui(BUTTON_FONT_DIP * self.scale);
            let button_color = if self.pressed {
                Color::from_rgb(0xC0, 0x12, 0x12)
            } else {
                RECORD_RED
            };
            surface.draw(BAR_BACK.with_alpha(0xFF), |p, _| {
                p.stroke_rounded(full.inflate(-0.5, -0.5), l.radius - 0.5, BAR_BORDER, 1.0);
                p.fill_ellipse(l.dot, RECORD_RED);
                p.text_at(&time, l.time_origin, &time_font, Color::WHITE);
                p.fill_rounded(l.button, BUTTON_RADIUS_DIP * self.scale, button_color);
                p.text_centered(&self.label, l.button, &button_font, Color::WHITE);
            });
            self.surface = Some(surface);
        }
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

impl Handler for Bar {
    fn handle(&mut self, hwnd: HWND, msg: u32, _wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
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
            WM_TIMER => invalidate(hwnd),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_SETCURSOR
                if (lparam.0 as u32 & 0xFFFF) == HTCLIENT && self.on_button(self.cursor()) =>
            {
                // SAFETY: the system hand cursor.
                unsafe {
                    if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN if self.on_button(local()) => {
                self.pressed = true;
                // SAFETY: capturing the mouse for our own window.
                unsafe {
                    SetCapture(hwnd);
                }
                invalidate(hwnd);
            }
            WM_LBUTTONUP if self.pressed => {
                self.pressed = false;
                // SAFETY: releasing our own capture.
                unsafe {
                    let _ = ReleaseCapture();
                }
                invalidate(hwnd);
                if self.on_button(local()) {
                    app::post(AppCommand::Recording(RecordingCommand::Stop));
                }
            }
            WM_CAPTURECHANGED => {
                if self.pressed {
                    self.pressed = false;
                    invalidate(hwnd);
                }
            }
            WM_DPICHANGED => {}
            // A backup for the app's own WM_DISPLAYCHANGE, which a modal loop on the UI
            // thread can swallow; the second of the two stops nothing.
            WM_DISPLAYCHANGE => {
                app::post(AppCommand::Recording(RecordingCommand::DisplayChanged));
            }
            WM_DESTROY => {
                // SAFETY: stopping the timer of our own window.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TICK_ID);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
