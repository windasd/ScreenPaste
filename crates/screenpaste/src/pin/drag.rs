//! The mouse on a pin (C# `PinWindow.Drag.cs`, and the wheel and middle button of
//! `PinWindow.cs`). The drag is done by hand, from the cursor's travel, rather than with
//! the system move loop, which would keep every key from the pin: so W/A/S/D move it a
//! pixel at a time while the button is held (they move the cursor, which the drag follows),
//! Shift snaps its edges to other pins, windows and screens (`magnetic_snap`), and the pins
//! picked with it move along. A press on the border band (or the shadow around it) scales
//! the pin instead, keeping its shape (`drag_edges_aspect`). Physical screen px throughout.

use screenpaste_core::editor::handle_geometry::{self, NE, NW, SE, SW};
use screenpaste_core::geom::{Point, Rect, Vector};
use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::output::magnetic_snap;
use screenpaste_core::output::pin_transform_state::PinTransformState;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW, SetCursor,
};
use windows::core::PCWSTR;

use super::keyboard::ZOOM_STEP;
use super::{Pin, layout, manager};
use crate::app;
use crate::win::{self as platform, screen};

/// The border band that resizes, at 100% scaling.
const RESIZE_BAND_DIP: f64 = 6.0;
/// How near an edge has to come to snap, at 100% scaling.
const SNAP_DISTANCE_DIP: f64 = 10.0;
/// A border drag keeps the shorter side this long.
const MIN_RESIZE_PX: f64 = 8.0;
/// A press that moved the pin further was a drag, not a click.
const CLICK_SLOP_PX: f64 = 4.0;

/// A left drag moving pins: where the cursor and each moving window's frame were when it
/// began, and what Shift snaps to (found the first time Shift is held).
#[derive(Debug)]
struct MoveDrag {
    start_cursor: Point,
    start_window: Rect,
    moving: Vec<(isize, Point)>,
    snap_targets: Option<Vec<Rect>>,
}

/// A border drag scaling the pin from `start_state`.
#[derive(Debug)]
struct BorderDrag {
    handle: usize,
    start_cursor: Point,
    start_image: Rect,
    start_state: PinTransformState,
}

#[derive(Debug, Default)]
pub(super) struct DragState {
    moving: Option<MoveDrag>,
    resizing: Option<BorderDrag>,
    /// The last press dragged the pin somewhere.
    press_moved: bool,
}

impl DragState {
    /// A left drag owns the pin's place or size.
    pub(super) fn busy(&self) -> bool {
        self.moving.is_some() || self.resizing.is_some()
    }
}

fn cursor() -> Point {
    let (x, y) = screen::cursor_pos();
    Point::new(f64::from(x), f64::from(y))
}

fn moved_past_slop(delta: Vector) -> bool {
    delta.x.abs() >= CLICK_SLOP_PX || delta.y.abs() >= CLICK_SLOP_PX
}

/// The system cursor for a border handle (or the arrow).
fn set_cursor_for(handle: Option<usize>) {
    let id: PCWSTR = match handle {
        Some(NW | SE) => IDC_SIZENWSE,
        Some(NE | SW) => IDC_SIZENESW,
        Some(handle_geometry::N | handle_geometry::S) => IDC_SIZENS,
        Some(_) => IDC_SIZEWE,
        None => IDC_ARROW,
    };
    // SAFETY: loading a shared system cursor and making it current.
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

impl Pin {
    /// A left press: a plain double-click closes the pin or toggles its thumbnail (as the
    /// settings say), a Shift double-click toggles the thumbnail and a Ctrl+click picks the
    /// pin or drops it from the selection. Any other press drags the pin (a plain one on a
    /// pin not picked ends the selection), or resizes it on the border band. A press during
    /// a right-drag cancels it. A quick press after a drag is a new press rather than a
    /// double-click.
    pub(super) fn on_left_down(&mut self, double: bool) {
        self.cancel_taps();
        let double_click = double && !self.drag.press_moved;
        self.drag.press_moved = false;
        if self.cancel_right_drag() {
            return;
        }
        let modifiers = platform::modifiers();
        if double_click && self.on_double_click(modifiers) {
            return;
        }
        if modifiers == ModifierKeys::CONTROL {
            manager::toggle_selected(&self.key);
            return;
        }
        if !manager::is_selected(&self.key) {
            manager::clear_selection();
        }
        match self.border_handle_at_cursor() {
            Some(handle) => self.begin_resize(handle),
            None => self.begin_move(),
        }
    }

    pub(super) fn on_left_up(&mut self) {
        self.cancel_taps();
        if !self.drag.busy() {
            return;
        }
        self.drag.moving = None;
        self.drag.resizing = None;
        // SAFETY: releasing the capture this pin took.
        unsafe {
            let _ = ReleaseCapture();
        }
    }

    /// The capture went elsewhere (another window took it, or it was released): whatever
    /// drag was under way ends.
    pub(super) fn on_capture_changed(&mut self, new_owner: HWND) {
        if new_owner == self.hwnd {
            return;
        }
        self.drag.moving = None;
        self.drag.resizing = None;
        self.drop_right_drag();
    }

    pub(super) fn on_mouse_move(&mut self) {
        if !self.tracking_mouse {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` is sized and names our own window.
            self.tracking_mouse = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
        self.follow_cursor();
    }

    /// The pointer left the pin: the loupe goes, unless a drag holds the mouse.
    pub(super) fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        // SAFETY: GetCapture has no preconditions.
        if unsafe { GetCapture() } != self.hwnd {
            self.hide_loupe();
        }
    }

    /// The cursor moved, by the mouse or by W/A/S/D: carry on the drag under way; the loupe
    /// follows either way.
    pub(super) fn follow_cursor(&mut self) {
        if self.drag.moving.is_some() {
            self.continue_move();
        } else if self.drag.resizing.is_some() {
            self.continue_resize();
        } else if self.thumb.right_drag_start.is_some() {
            self.continue_right_drag();
        }
        self.update_loupe();
    }

    /// WM_SETCURSOR: the resize arrow for the border handle under the cursor (or the one
    /// being dragged), else the usual one.
    pub(super) fn set_hover_cursor(&self) {
        let handle = match &self.drag.resizing {
            Some(r) => Some(r.handle),
            None if self.drag.moving.is_some() => None,
            None => self.border_handle_at_cursor(),
        };
        set_cursor_for(handle);
    }

    // ------------------------------------------------------------------ move ---

    fn begin_move(&mut self) {
        let window = self.screen_rect();
        if window.is_empty() {
            return;
        }
        let me = self.key.0;
        let moving: Vec<(isize, Point)> = manager::group_of(&self.key)
            .into_iter()
            .map(|h| {
                let r = if h == me {
                    window
                } else {
                    manager::screen_rect_of(h)
                };
                (h, r)
            })
            .filter(|(_, r)| !r.is_empty())
            .map(|(h, r)| (h, r.top_left()))
            .collect();
        self.drag.moving = Some(MoveDrag {
            start_cursor: cursor(),
            start_window: window,
            moving,
            snap_targets: None,
        });
        // SAFETY: capturing the mouse for our own window during the drag.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    /// Every moving window goes as far as the cursor has; with Shift held, this pin's edges
    /// snap and the others keep their places beside it.
    fn continue_move(&mut self) {
        let Some(start_cursor) = self.drag.moving.as_ref().map(|m| m.start_cursor) else {
            return;
        };
        let mut delta = cursor() - start_cursor;
        if moved_past_slop(delta) {
            self.drag.press_moved = true;
        }
        if platform::modifiers().contains(ModifierKeys::SHIFT) {
            delta = self.snapped(delta);
        }
        let me = self.key.0;
        let moving = self
            .drag
            .moving
            .as_ref()
            .map(|m| m.moving.clone())
            .unwrap_or_default();
        for (h, top_left) in moving {
            if h == me {
                self.move_window_to(top_left + delta);
            } else {
                manager::with_pin(h, |p| p.move_window_to(top_left + delta));
            }
        }
    }

    /// The drag's travel, changed so this pin's frame lands on the nearest edges in reach.
    fn snapped(&mut self, delta: Vector) -> Vector {
        let threshold = SNAP_DISTANCE_DIP * self.dpi;
        let Some(drag) = self.drag.moving.as_mut() else {
            return delta;
        };
        if drag.snap_targets.is_none() {
            let moving: Vec<isize> = drag.moving.iter().map(|(h, _)| *h).collect();
            drag.snap_targets = Some(snap_targets(&moving));
        }
        let targets = drag.snap_targets.as_deref().unwrap_or_default();
        let moved = drag.start_window.offset_by(delta);
        let snapped = magnetic_snap::snap(moved, targets, threshold);
        delta + (snapped.top_left() - moved.top_left())
    }

    // ---------------------------------------------------------------- resize ---

    /// The border handle under the cursor, or `None`: inside the band (the shadow around
    /// the frame counts as the band's outer part), on a thumbnail (which has no border to
    /// drag) or on a pin letting clicks through.
    fn border_handle_at_cursor(&self) -> Option<usize> {
        if self.thumb.view.is_some() || self.click_through {
            return None;
        }
        let frame = self.screen_rect();
        let window = self.window_bounds()?.to_rect();
        if frame.is_empty() {
            return None;
        }
        let at = cursor();
        if !window.contains(at) {
            return None;
        }
        // On the shadow: as if on the frame's nearest pixel.
        let at = Point::new(
            at.x.clamp(frame.left(), frame.right() - 1.0),
            at.y.clamp(frame.top(), frame.bottom() - 1.0),
        );
        // A small pin keeps most of itself for dragging.
        let band = (RESIZE_BAND_DIP * self.dpi).min(frame.width.min(frame.height) / 4.0);
        handle_geometry::border_handle_at(frame, at, band)
    }

    fn begin_resize(&mut self, handle: usize) {
        self.drag.resizing = Some(BorderDrag {
            handle,
            start_cursor: cursor(),
            start_image: self.image_rect(),
            start_state: self.state,
        });
        // SAFETY: capturing the mouse for our own window during the drag.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    /// Scale the pin as its border is dragged: the new width as a zoom (within the zoom's
    /// range), the opposite edge or corner kept still.
    fn continue_resize(&mut self) {
        let Some(r) = &self.drag.resizing else {
            return;
        };
        let (handle, start_image, start_state) = (r.handle, r.start_image, r.start_state);
        let delta = cursor() - r.start_cursor;
        if moved_past_slop(delta) {
            self.drag.press_moved = true;
        }
        let target = handle_geometry::drag_edges_aspect(
            start_image,
            handle,
            delta.x,
            delta.y,
            MIN_RESIZE_PX,
        );
        let next = start_state.with_zoom(start_state.zoom() * target.width / start_image.width);
        // Capped as `present` will cap it, so the anchored corner stays put at the limit.
        let (sw, sh) = self.source_size();
        let next = layout::fit_zoom(next, sw, sh, self.inset());
        let (w, h) = self.output_size(&next);
        let at = handle_geometry::resize_anchored(start_image, handle, f64::from(w), f64::from(h));
        self.present(next, at.top_left());
    }

    // ---------------------------------------------------------- wheel, middle ---

    /// The wheel zooms, anchored at the cursor (or the top-left with `pin_zoom_at_cursor`
    /// off); with Ctrl it steps the opacity instead, of every pin picked with this one too.
    pub(super) fn on_wheel(&mut self, delta: i16) {
        self.cancel_taps();
        let notch = i32::from(delta.signum());
        if notch == 0 {
            return;
        }
        if platform::modifiers().contains(ModifierKeys::CONTROL) {
            self.for_group(|p| p.apply_centered(p.state.with_opacity_step(notch)));
            return;
        }
        if self.drag.resizing.is_some() {
            return; // the border drag owns the size
        }
        let factor = if notch > 0 {
            ZOOM_STEP
        } else {
            1.0 / ZOOM_STEP
        };
        let anchor = self.pointer_anchor();
        self.apply(self.state.zoom_by(factor), anchor);
    }

    /// A middle-click resets to 100% size and opacity; the next one goes back. Pins picked
    /// with this one reset about their own centres.
    pub(super) fn on_middle_down(&mut self) {
        self.cancel_taps();
        if self.drag.busy() {
            return;
        }
        let anchor = self.pointer_anchor();
        let me = self.key.0;
        self.for_group(|p| {
            let next = p.state.toggle_reset();
            if p.key.0 == me {
                p.apply(next, anchor);
            } else {
                p.apply_centered(next);
            }
        });
    }

    /// Where a mouse zoom is anchored: the cursor, or the image's top-left (how pins always
    /// zoomed) with `pin_zoom_at_cursor` off.
    fn pointer_anchor(&self) -> Point {
        if app::settings().pin_zoom_at_cursor {
            cursor()
        } else {
            self.image_rect().top_left()
        }
    }
}

/// What a Shift+drag snaps to: the other shown pins, the visible top-level windows (not the
/// pins themselves, which may be moving) and each screen's edges and work area.
fn snap_targets(moving: &[isize]) -> Vec<Rect> {
    let pins = manager::handles();
    let mut targets: Vec<Rect> = manager::visible_handles()
        .into_iter()
        .filter(|h| !moving.contains(h))
        .map(manager::screen_rect_of)
        .collect();
    targets.extend(
        screen::enumerate_windows(None)
            .into_iter()
            .filter(|w| !pins.contains(&w.hwnd))
            .map(|w| w.bounds.to_rect()),
    );
    for monitor in screen::monitors() {
        targets.push(monitor.bounds.to_rect());
        targets.push(monitor.work.to_rect());
    }
    targets
}
