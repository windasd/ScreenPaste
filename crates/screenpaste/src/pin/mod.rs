//! Pins (C# `Output/PinWindow*.cs`, `PinManager.cs`, `PinLoupe.cs`, `TextPinRenderer.cs`):
//! frameless, always-on-top windows that pin an image onto the screen.
//!
//! A pin shows its image through a [`PinTransformState`] (zoom, quarter turns, flips,
//! opacity, grayscale, invert), drawn with Direct2D into a per-pixel-alpha layered window
//! (`UpdateLayeredWindow`): a one-pixel frame around the image and a soft shadow around the
//! frame. Everything is in physical px; where the pin is gets read back from the window
//! before every change, since it may have been dragged since. Copy, save and print take the
//! image as it is shown, at its own resolution.
//!
//! The parts mirror the C# partial files: the keys ([`keyboard`]), dragging, snapping and
//! border resizing ([`drag`]), thumbnail mode ([`thumbnail`]), the Alt loupe ([`loupe`]),
//! closing, double-clicks and dropped files ([`lifecycle`]), the outputs ([`outputs`]), the
//! right-click menu ([`menu`]) and the registry of open pins ([`manager`]). Anything modal
//! (the menu, the save and print dialogs, message boxes) runs from the app's command
//! handling as a [`PinTask`], never inside a pin's window handler.

mod drag;
mod keyboard;
mod layout;
mod lifecycle;
mod loupe;
mod manager;
mod menu;
mod outputs;
mod render;
mod tasks;
mod text_render;
mod thumbnail;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use screenpaste_core::geom::{PixelRect, Point};
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::closed_pin_history::PinCloseKind;
use screenpaste_core::output::pin_content::PinContent;
use screenpaste_core::output::pin_geometry;
use screenpaste_core::output::pin_transform_state::PinTransformState;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Shell::HDROP;
use windows::Win32::UI::WindowsAndMessaging::{
    HTCLIENT, WM_ACTIVATE, WM_ACTIVATEAPP, WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE,
    WM_CONTEXTMENU, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SHOWWINDOW,
    WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::app;
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};

pub use manager::{
    make_all_clickable, set_capture_active, toggle_all_visible, toggle_click_through_at,
};
pub use outputs::delete_stale_clips_in_background;
pub use tasks::{PinTask, paste_or_restore, run_task};

const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Pin");
/// Posted to a pin to draw itself again (its frame, after the selection changed).
const WM_PIN_REFRESH: u32 = WM_APP + 0x40;
/// The quick-save flash's animation timer.
const FLASH_TIMER: usize = 1;

/// A pin's identity in the selection, which tells pins apart by `Arc` pointer: its window.
pub(crate) struct PinKey(pub isize);

/// One pin window's state. The window framework owns it (and [`manager`] keeps a second
/// handle), so another pin's handler reaches it through [`manager::with_pin`].
pub(crate) struct Pin {
    hwnd: HWND,
    key: Arc<PinKey>,
    /// What is pinned, as it came; a dropped file or Ctrl+V replaces it.
    content: PinContent,
    state: PinTransformState,
    /// Where the image's top-left goes before the window is first placed (physical px).
    start: Point,
    /// Physical px per DIP on the pin's monitor.
    dpi: f64,
    placed: bool,
    closed: bool,
    click_through: bool,
    active: bool,
    surface: render::LayeredSurface,
    bitmap: Option<render::BitmapCache>,
    /// The content's image with the state's effects, kept until they change.
    effected: Option<(bool, bool, Arc<BgraImage>)>,
    drag: drag::DragState,
    thumb: thumbnail::ThumbState,
    keys: keyboard::KeyState,
    loupe: loupe::LoupeState,
    /// The first double-click's question is on its way.
    asking_double_click: bool,
    /// When quick save's white flash began.
    flash_started: Option<Instant>,
    /// WM_MOUSELEAVE is asked for.
    tracking_mouse: bool,
}

/// Show `image` as a new pin with its top-left at `at` (physical screen px), taking the
/// focus (a capture's pin, a file dropped with Shift).
pub fn open(image: Arc<BgraImage>, at: (i32, i32)) {
    let content = PinContent::new(image);
    if let Some(hwnd) = create(content, at.0, at.1, PinTransformState::IDENTITY) {
        manager::show_new(hwnd, true);
    }
}

/// A pasted or restored pin (C# `PinManager.Show`): while a capture is up it does not take
/// the focus, so the overlay keeps the keyboard (Snipaste pastes while snipping).
pub(crate) fn open_content(content: PinContent, left: i32, top: i32, state: PinTransformState) {
    if let Some(hwnd) = create(content, left, top, state) {
        manager::show_new(hwnd, !manager::capture_active());
    }
}

/// A pin window showing `content` as `state` turns, zooms and fades it, the image's
/// top-left at (`left`, `top`) in physical screen px; drawn, not shown yet.
fn create(content: PinContent, left: i32, top: i32, state: PinTransformState) -> Option<HWND> {
    let (w, h) = pin_geometry::output_pixel_size(
        content.image.width() as i32,
        content.image.height() as i32,
        state.rotation(),
        state.zoom(),
    );
    let inset = layout::margin_at(1.0) + layout::FRAME_PX;
    let bounds = PixelRect::new(left - inset, top - inset, w + 2 * inset, h + 2 * inset);
    let pin = Rc::new(RefCell::new(Pin::new(content, left, top, state)));
    let created = window::create(
        &CreateSpec {
            class: &CLASS,
            title: "ScreenPaste Pin",
            ex_style: WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            bounds,
            owner: None,
        },
        pin.clone(),
    );
    let hwnd = match created {
        Ok(hwnd) => hwnd,
        Err(e) => {
            app::log_error(&format!("creating a pin window failed: {e}"));
            return None;
        }
    };
    let key = {
        let mut p = pin.borrow_mut();
        p.attach(hwnd);
        Arc::clone(&p.key)
    };
    manager::register(hwnd, key, pin);
    Some(hwnd)
}

impl Pin {
    fn new(content: PinContent, left: i32, top: i32, state: PinTransformState) -> Pin {
        Pin {
            hwnd: HWND::default(),
            key: Arc::new(PinKey(0)),
            content,
            state,
            start: Point::new(f64::from(left), f64::from(top)),
            dpi: 1.0,
            placed: false,
            closed: false,
            click_through: false,
            active: false,
            surface: render::LayeredSurface::default(),
            bitmap: None,
            effected: None,
            drag: drag::DragState::default(),
            thumb: thumbnail::ThumbState::default(),
            keys: keyboard::KeyState::default(),
            loupe: loupe::LoupeState::default(),
            asking_double_click: false,
            flash_started: None,
            tracking_mouse: false,
        }
    }

    /// The window exists: learn its monitor's scale, keep the IME off (so 1-6, W/A/S/D and C
    /// arrive as keys while a Chinese or Japanese IME is on), take dropped files, and draw
    /// the pin where it goes.
    fn attach(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.key = Arc::new(PinKey(hwnd.0 as isize));
        self.dpi = layout::window_scale(hwnd);
        lifecycle::prepare_window(hwnd);
        let start = self.start;
        self.present(self.state, start);
    }
}

fn handled(done: bool) -> Option<LRESULT> {
    done.then_some(LRESULT(0))
}

fn low_word(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

impl Handler for Pin {
    fn handle(&mut self, _hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            // The drag is done by hand, so the whole pin (shadow included) is client area.
            WM_NCHITTEST => return Some(LRESULT(HTCLIENT as isize)),
            WM_SETCURSOR if low_word(lparam.0 as usize) == HTCLIENT => {
                self.set_hover_cursor();
                return Some(LRESULT(1));
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_MOUSEMOVE => self.on_mouse_move(),
            WM_MOUSELEAVE => self.on_mouse_leave(),
            WM_LBUTTONDOWN => self.on_left_down(false),
            WM_LBUTTONDBLCLK => self.on_left_down(true),
            WM_LBUTTONUP => self.on_left_up(),
            WM_RBUTTONDOWN => self.on_right_down(),
            WM_RBUTTONUP => self.on_right_up(),
            WM_MBUTTONDOWN => self.on_middle_down(),
            WM_MBUTTONUP => self.cancel_taps(),
            WM_MOUSEWHEEL => self.on_wheel((wparam.0 >> 16) as u16 as i16),
            WM_CAPTURECHANGED => self.on_capture_changed(HWND(lparam.0 as *mut _)),
            WM_CONTEXTMENU => self.open_menu(lparam.0 == -1),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                return handled(self.on_key_down(wparam.0 as u32, lparam));
            }
            WM_KEYUP | WM_SYSKEYUP => return handled(self.on_key_up(wparam.0 as u32)),
            WM_CHAR | WM_SYSCHAR => return handled(self.on_char(wparam.0 as u32)),
            WM_ACTIVATE => self.on_activate(low_word(wparam.0) != 0),
            WM_ACTIVATEAPP => {
                // Another app taking the focus (a click on the desktop) ends the selection.
                if wparam.0 == 0 {
                    manager::clear_selection();
                }
                return None;
            }
            WM_SHOWWINDOW => {
                if wparam.0 == 0 {
                    self.hide_loupe();
                    // A hidden window hears no WM_MOUSELEAVE: ask again once shown.
                    self.tracking_mouse = false;
                }
                return None;
            }
            WM_DPICHANGED => self.on_dpi_changed(low_word(wparam.0)),
            WM_DROPFILES => self.on_drop_files(HDROP(wparam.0 as *mut _)),
            WM_TIMER if wparam.0 == FLASH_TIMER => self.on_flash_timer(),
            WM_PIN_REFRESH => {
                self.sync_dpi();
                self.redraw();
            }
            // Alt+F4 and the like close recoverably, as Esc does.
            WM_CLOSE => self.close_as(PinCloseKind::Recoverable),
            WM_DESTROY => self.on_destroyed(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
