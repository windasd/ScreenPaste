//! Pins (C# `PinWindow`): an image kept on top of everything, moved by dragging, zoomed with
//! the wheel, copied or saved from the keyboard, closed with Esc or a double-click.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{PixelRect, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::{Key, ModifierKeys};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetWindowRect, HTCAPTION, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetForegroundWindow, SetWindowPos, ShowWindow, WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_PAINT, WM_SIZE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::app;
use crate::gfx::bitmap_of;
use crate::gfx::surface::Surface;
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};
use crate::win::{self as platform, clipboard};

const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Pin");
const ACCENT: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);
const IDLE_BORDER: Color = Color::from_argb(0x80, 0x80, 0x80, 0x80);
const WHEEL_DELTA: f64 = 120.0;
/// One wheel notch zooms by this factor.
const ZOOM_STEP: f64 = 1.1;
/// C# PinTransformState.MinZoom / MaxZoom.
const MIN_ZOOM: f64 = 0.1;
const MAX_ZOOM: f64 = 8.0;

struct Pin {
    hwnd: HWND,
    image: Arc<BgraImage>,
    zoom: f64,
    active: bool,
    surface: Option<Surface>,
    bitmap: Option<(u64, ID2D1Bitmap)>,
}

/// Show `image` as a new pin with its top-left at `at` (physical screen px).
pub fn open(image: Arc<BgraImage>, at: (i32, i32)) {
    let bounds = PixelRect::new(at.0, at.1, image.width() as i32, image.height() as i32);
    let pin = Rc::new(RefCell::new(Pin {
        hwnd: HWND::default(),
        image,
        zoom: 1.0,
        active: true,
        surface: None,
        bitmap: None,
    }));
    let created = window::create(
        &CreateSpec {
            class: &CLASS,
            title: "ScreenPaste Pin",
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            bounds,
            owner: None,
        },
        pin.clone(),
    );
    let Ok(hwnd) = created else {
        app::log_error("creating a pin window failed");
        return;
    };
    {
        let mut p = pin.borrow_mut();
        p.hwnd = hwnd;
        p.surface = Some(Surface::new(hwnd));
    }
    // SAFETY: showing and activating our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

impl Pin {
    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn window_rect(&self) -> PixelRect {
        let mut r = RECT::default();
        // SAFETY: r is a valid out pointer.
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        PixelRect::from_ltrb(r.left, r.top, r.right, r.bottom)
    }

    /// Zoom by `factor` about the screen point (`x`, `y`).
    fn zoom_by(&mut self, factor: f64, x: i32, y: i32) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if (zoom - self.zoom).abs() < f64::EPSILON {
            return;
        }
        let r = self.window_rect();
        let k = zoom / self.zoom;
        let w = (self.image.width() as f64 * zoom).round().max(1.0) as i32;
        let h = (self.image.height() as f64 * zoom).round().max(1.0) as i32;
        let left = x - ((x - r.x) as f64 * k).round() as i32;
        let top = y - ((y - r.y) as f64 * k).round() as i32;
        self.zoom = zoom;
        // SAFETY: moving our own window.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                left,
                top,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.invalidate();
    }

    fn close(&mut self) {
        // SAFETY: destroying our own window.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn on_key(&mut self, key: Key, modifiers: ModifierKeys) {
        let ctrl = modifiers == ModifierKeys::CONTROL;
        match key {
            Key::Escape => self.close(),
            Key::C if ctrl => {
                clipboard::set_image(Some(self.hwnd), &self.image);
            }
            Key::W if ctrl => self.close(),
            _ => {}
        }
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        if let Some(mut surface) = self.surface.take() {
            let r = self.window_rect();
            let client = Rect::new(0.0, 0.0, r.width as f64, r.height as f64);
            let image = self.image.clone();
            let active = self.active;
            let cached = self.bitmap.clone();
            let mut uploaded = None;
            surface.draw(Color::BLACK, |p, generation| {
                let bmp = match cached.filter(|(g, _)| *g == generation) {
                    Some((_, b)) => Some(b),
                    None => bitmap_of(p.target(), &image)
                        .ok()
                        .inspect(|b| uploaded = Some((generation, b.clone()))),
                };
                if let Some(b) = &bmp {
                    p.bitmap(b, client, None, 1.0, true);
                }
                p.stroke_rect(
                    client.inflate(-0.5, -0.5),
                    if active { ACCENT } else { IDLE_BORDER },
                    1.0,
                );
            });
            if uploaded.is_some() {
                self.bitmap = uploaded;
            }
            self.surface = Some(surface);
        }
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

impl Handler for Pin {
    fn handle(&mut self, _hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SIZE => {
                if let Some(s) = &mut self.surface {
                    s.resize();
                }
                self.invalidate();
            }
            // The whole pin drags the window.
            WM_NCHITTEST => return Some(LRESULT(HTCAPTION as isize)),
            WM_NCLBUTTONDBLCLK => self.close(),
            WM_ACTIVATE => {
                self.active = (wparam.0 & 0xFFFF) != 0;
                self.invalidate();
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / WHEEL_DELTA;
                let (x, y) = window::point_of(lparam);
                self.zoom_by(ZOOM_STEP.powf(delta), x, y);
            }
            WM_KEYDOWN => self.on_key(Key::from_vk(wparam.0 as u32), platform::modifiers()),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
