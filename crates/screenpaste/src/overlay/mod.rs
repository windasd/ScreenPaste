//! The capture overlay (C# `CaptureOverlayWindow`): a topmost window over the whole
//! virtual desktop showing the frozen screenshot. The user frames an area (dragging, or
//! clicking a detected window), then annotates it and copies, saves or pins it.
//!
//! Overlay-local coordinates are physical pixels with the virtual desktop's top-left at the
//! origin, so they index the screenshot directly.

mod render;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, HTCLIENT, IDC_CROSS, LoadCursorW, SW_SHOW, SetCursor, SetForegroundWindow,
    ShowWindow, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE,
    WM_SYSKEYDOWN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{self, AppCommand, CaptureMode};
use crate::gfx::surface::Surface;
use crate::win::screen::{self, DetectedWindow};
use crate::win::tray::BalloonIcon;
use crate::win::window::{self, ClassSpec, CreateSpec, Handler, point_of};
use crate::win::{self as platform, clipboard};

/// A press that moves less than this is a click (picks the detected window).
const CLICK_SLOP: f64 = 3.0;

const CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.Overlay")
};

/// Where the capture is.
enum Phase {
    /// Framing the area: hovering outlines a window, dragging frames a rectangle.
    Selecting {
        drag_start: Option<Point>,
        hover: Option<Rect>,
    },
    /// The area is chosen.
    Editing { selection: Rect },
}

pub(crate) struct Overlay {
    hwnd: HWND,
    /// The virtual desktop in screen coordinates (the overlay covers exactly this).
    screen: PixelRect,
    shot: Arc<BgraImage>,
    windows: Vec<DetectedWindow>,
    mode: CaptureMode,
    phase: Phase,
    cursor: Point,
    surface: Option<Surface>,
    shot_bitmap: Option<(u64, ID2D1Bitmap)>,
}

/// Bring a running capture to the front.
pub fn activate(hwnd: HWND) {
    // SAFETY: activating our own window.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Capture the screen and open the overlay over it.
pub fn open(mode: CaptureMode, preset: Option<PixelRect>) -> Result<HWND, String> {
    let screen = screen::virtual_screen();
    let shot = screen::capture(screen).ok_or_else(|| "screen capture failed".to_owned())?;
    let windows = screen::enumerate_windows(None)
        .into_iter()
        .map(|w| DetectedWindow {
            bounds: to_local_px(&w.bounds, &screen),
            ..w
        })
        .collect();
    let (cx, cy) = screen::cursor_pos();
    let phase = match preset {
        Some(r) => Phase::Editing {
            selection: clip_to(&to_local_px(&r, &screen).to_rect(), &screen),
        },
        None => Phase::Selecting {
            drag_start: None,
            hover: None,
        },
    };
    let overlay = Rc::new(RefCell::new(Overlay {
        hwnd: HWND::default(),
        screen,
        shot: Arc::new(shot),
        windows,
        mode,
        phase,
        cursor: Point::new((cx - screen.x) as f64, (cy - screen.y) as f64),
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
        overlay.clone(),
    )
    .map_err(|e| e.message())?;
    {
        let mut o = overlay.borrow_mut();
        o.hwnd = hwnd;
        o.surface = Some(Surface::new(hwnd));
        o.update_hover();
    }
    // SAFETY: showing and focusing our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(hwnd)
}

/// A screen rectangle moved into overlay-local pixels.
fn to_local_px(r: &PixelRect, screen: &PixelRect) -> PixelRect {
    PixelRect::new(r.x - screen.x, r.y - screen.y, r.width, r.height)
}

/// `r` clipped to the overlay.
fn clip_to(r: &Rect, screen: &PixelRect) -> Rect {
    let full = Rect::new(0.0, 0.0, screen.width as f64, screen.height as f64);
    let c = r.intersect(&full);
    if c.is_empty() { full } else { c }
}

impl Overlay {
    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn close(&mut self) {
        // SAFETY: destroying our own window; WM_DESTROY tells the app.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    /// The window under the cursor while framing.
    fn update_hover(&mut self) {
        let (x, y) = (self.cursor.x as i32, self.cursor.y as i32);
        let hover = screen::window_at(&self.windows, x, y)
            .map(|w| clip_to(&w.bounds.to_rect(), &self.screen))
            .or_else(|| {
                // No window: the monitor under the cursor.
                let m = screen::monitor_at(x + self.screen.x, y + self.screen.y);
                Some(clip_to(
                    &to_local_px(&m.bounds, &self.screen).to_rect(),
                    &self.screen,
                ))
            });
        if let Phase::Selecting {
            hover: h,
            drag_start: None,
        } = &mut self.phase
        {
            *h = hover;
        }
    }

    /// The area currently lit: the selection, the rectangle being dragged, or the window
    /// under the cursor.
    fn lit_rect(&self) -> Option<Rect> {
        match &self.phase {
            Phase::Editing { selection } => Some(*selection),
            Phase::Selecting {
                drag_start: Some(start),
                ..
            } => Some(Rect::from_points(*start, self.cursor)),
            Phase::Selecting { hover, .. } => *hover,
        }
    }

    fn on_mouse_move(&mut self, p: Point) {
        self.cursor = p;
        if matches!(
            self.phase,
            Phase::Selecting {
                drag_start: None,
                ..
            }
        ) {
            self.update_hover();
        }
        self.invalidate();
    }

    fn on_left_down(&mut self, p: Point) {
        self.cursor = p;
        if let Phase::Selecting { drag_start, .. } = &mut self.phase {
            *drag_start = Some(p);
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
        }
        self.invalidate();
    }

    fn on_left_up(&mut self, p: Point) {
        self.cursor = p;
        if let Phase::Selecting {
            drag_start: Some(start),
            hover,
        } = &self.phase
        {
            // SAFETY: releasing our own capture.
            unsafe {
                let _ = ReleaseCapture();
            }
            let dragged = (p - *start).length() >= CLICK_SLOP;
            let chosen = if dragged {
                Some(clip_to(&Rect::from_points(*start, p), &self.screen))
            } else {
                *hover
            };
            match chosen.filter(|r| r.width >= 1.0 && r.height >= 1.0) {
                Some(selection) => self.choose(selection),
                None => {
                    self.phase = Phase::Selecting {
                        drag_start: None,
                        hover: None,
                    }
                }
            }
        }
        self.invalidate();
    }

    /// The area is framed: act on it as the capture mode says.
    fn choose(&mut self, selection: Rect) {
        self.phase = Phase::Editing { selection };
        match self.mode {
            CaptureMode::Copy | CaptureMode::LastAreaCopy | CaptureMode::FullScreenCopy => {
                self.copy()
            }
            CaptureMode::Pin => self.pin(),
            CaptureMode::CopyAndPin => {
                self.copy_only();
                self.pin();
            }
            CaptureMode::Normal | CaptureMode::ActiveWindow | CaptureMode::ActiveScreen => {}
        }
    }

    /// The framed pixels with the annotations drawn in.
    fn result_image(&self) -> Option<BgraImage> {
        let Phase::Editing { selection } = &self.phase else {
            return None;
        };
        self.shot.crop(PixelRect::rounded(selection))
    }

    fn copy_only(&self) -> bool {
        let Some(img) = self.result_image() else {
            return false;
        };
        clipboard::set_image(Some(self.hwnd), &img)
    }

    fn copy(&mut self) {
        self.copy_only();
        self.close();
    }

    fn pin(&mut self) {
        let Phase::Editing { selection } = &self.phase else {
            return;
        };
        let at = (
            selection.x as i32 + self.screen.x,
            selection.y as i32 + self.screen.y,
        );
        if let Some(img) = self.result_image() {
            app::post(AppCommand::Pin {
                image: Arc::new(img),
                at,
            });
        }
        self.close();
    }

    /// Quick save: a time-stamped PNG in the save folder.
    fn quick_save(&mut self) {
        let Some(img) = self.result_image() else {
            return;
        };
        let dir = std::path::PathBuf::from(app::settings().save_directory);
        let path = dir.join(format!("ScreenPaste_{}.png", app::file_stamp()));
        let saved = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|_| crate::gfx::encode_png(&img).map_err(|e| e.message()))
            .and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
        match saved {
            Ok(()) => app::post(AppCommand::Balloon {
                text: loc::tf("msg.saved", &[&path.display()]),
                icon: BalloonIcon::Info,
            }),
            Err(e) => app::post(AppCommand::Balloon {
                text: e,
                icon: BalloonIcon::Error,
            }),
        }
        self.close();
    }

    fn on_right_up(&mut self) {
        match self.phase {
            // Right-click while editing goes back to framing; while framing it cancels.
            Phase::Editing { .. } => {
                self.phase = Phase::Selecting {
                    drag_start: None,
                    hover: None,
                };
                self.update_hover();
                self.invalidate();
            }
            Phase::Selecting { .. } => self.close(),
        }
    }

    fn on_key(&mut self, key: Key, modifiers: ModifierKeys) {
        let ctrl = modifiers == ModifierKeys::CONTROL;
        match (key, &self.phase) {
            (Key::Escape, _) => self.close(),
            (Key::Return, Phase::Editing { .. }) => self.copy(),
            (Key::C, Phase::Editing { .. }) if ctrl => self.copy(),
            (Key::T, Phase::Editing { .. }) if ctrl => self.pin(),
            (Key::S, Phase::Editing { .. }) if ctrl => self.quick_save(),
            _ => {}
        }
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        let Some(mut surface) = self.surface.take() else {
            return;
        };
        surface.draw(Color::BLACK, |painter, generation| {
            render::frame(self, painter, generation)
        });
        self.surface = Some(surface);
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

impl Handler for Overlay {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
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
            WM_LBUTTONDBLCLK => {
                if matches!(self.phase, Phase::Editing { .. }) {
                    self.copy();
                } else {
                    self.on_left_down(local());
                }
            }
            WM_RBUTTONUP => self.on_right_up(),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.on_key(Key::from_vk(wparam.0 as u32), platform::modifiers())
            }
            // The overlay always covers the whole desktop: ignore the suggested rect.
            WM_DPICHANGED => return Some(LRESULT(0)),
            WM_DESTROY => {
                let _ = hwnd;
                app::post(AppCommand::CaptureClosed);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
