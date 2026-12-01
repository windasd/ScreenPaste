//! The selection phase: framing the capture region (C# `CaptureOverlayWindow.Selecting.cs`).
//! Hovering highlights the UI element or window under the cursor (Tab switches element /
//! window detection, the wheel walks the element levels) and a click takes it; a drag draws a
//! rubber band (Shift: a square, Space held: the band moves instead of growing; a right-click
//! drops it, and with no drag a right-click leaves). Space takes the highlighted area and
//! Ctrl+A the cursor's screen, then all screens. W/A/S/D and the arrows nudge the cursor a
//! pixel at a time, which any drag follows, and an Alt tap toggles crosshair guide lines.

use screenpaste_core::capture::detection_chooser::{self, DetectMode};
use screenpaste_core::editor::selection_geometry;
use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::input::cursor_nudge;
use screenpaste_core::input::key::{Key, ModifierKeys};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

use super::{Overlay, Phase, left_button_down, to_local_px};
use crate::app;
use crate::win as platform;
use crate::win::screen;

/// A press that moves less than this is a click (takes the detected area).
const CLICK_SLOP: f64 = 3.0;
/// A framed area smaller than this on a side is a stray drag.
const MIN_FRAMED: f64 = 4.0;
/// Auto-repeats of a held nudge key counted at most (the step has long capped by then).
const MAX_NUDGE_REPEAT: i32 = 64;

/// The rubber band while framing.
#[derive(Debug, Default)]
pub(super) struct Framing {
    /// The left button went down while framing.
    pub pressed: bool,
    /// The band's anchor corner.
    pub start: Point,
    /// The pointer at the previous drag move.
    pub last: Point,
    /// The press has moved far enough to be a drag.
    pub dragging: bool,
    /// A right-click dropped the drag: wait for the button to come up.
    pub aborted: bool,
}

/// Hover detection: what is highlighted under the cursor.
#[derive(Debug, Default)]
pub(super) struct Detect {
    pub mode: DetectMode,
    /// 0 = the deepest element … N = the whole window (the wheel walks it).
    pub level: i32,
    /// How many candidates the chain under the cursor has.
    pub candidates: usize,
    pub hover_window: isize,
    /// The highlighted area, overlay-local.
    pub rect: Option<Rect>,
}

impl Overlay {
    /// The rubber band for pointer `p`. Space held moves the anchor along with the pointer,
    /// so the band travels instead of growing; Shift squares it.
    fn track_drag(&mut self, p: Point) -> Rect {
        let bounds = self.bounds();
        if self.space_held {
            self.framing.start =
                selection_geometry::translate(self.framing.start, p - self.framing.last, bounds);
        }
        self.framing.last = p;
        if platform::modifiers().contains(ModifierKeys::SHIFT) {
            selection_geometry::square(self.framing.start, p, bounds)
        } else {
            Rect::from_points(self.framing.start, p)
        }
    }

    /// The band being dragged, if any.
    pub(super) fn framing_rect(&self) -> Option<Rect> {
        let f = &self.framing;
        (self.phase == Phase::Selecting && f.pressed && f.dragging && !f.aborted).then(|| {
            if platform::modifiers().contains(ModifierKeys::SHIFT) {
                selection_geometry::square(f.start, f.last, self.bounds())
            } else {
                Rect::from_points(f.start, f.last)
            }
        })
    }

    pub(super) fn framing_down(&mut self, p: Point) {
        self.framing = Framing {
            pressed: true,
            start: p,
            last: p,
            dragging: false,
            aborted: false,
        };
        // SAFETY: capturing the mouse for our own window; released on button up.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    pub(super) fn framing_move(&mut self, p: Point) {
        if self.framing.pressed && !self.framing.aborted && left_button_down() {
            let f = &mut self.framing;
            if !f.dragging
                && ((p.x - f.start.x).abs() > CLICK_SLOP || (p.y - f.start.y).abs() > CLICK_SLOP)
            {
                f.dragging = true;
            }
            if f.dragging {
                self.track_drag(p);
            } else {
                self.framing.last = p;
            }
        } else {
            self.update_detect();
        }
    }

    pub(super) fn framing_up(&mut self, p: Point) {
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        if !self.framing.pressed || self.framing.aborted {
            self.framing = Framing::default();
            return; // the cancelled press ends here, taking nothing
        }
        let chosen = if self.framing.dragging {
            Some(self.track_drag(p))
        } else {
            self.detect.rect
        };
        self.framing = Framing::default();
        self.space_held = false;
        match chosen {
            Some(r) if r.width >= MIN_FRAMED && r.height >= MIN_FRAMED => self.accept_region(r),
            _ => self.update_detect(),
        }
    }

    /// Right-click mid-drag: drop the rubber band and go back to hovering. The press that
    /// started it is ignored until the button comes up.
    pub(super) fn cancel_selecting_drag(&mut self) {
        self.framing.aborted = true;
        self.framing.dragging = false;
        self.space_held = false;
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        self.update_detect();
    }

    /// Hover auto-detect: snap to the deepest cached UI element under the cursor, falling
    /// back to the whole window until its scan lands. The level (wheel) walks outward toward
    /// the window, and window mode (Tab) always takes the window.
    pub(super) fn update_detect(&mut self) {
        if self.phase != Phase::Selecting {
            return;
        }
        let (lx, ly) = (self.cursor.x.round() as i32, self.cursor.y.round() as i32);
        let (sx, sy) = (lx + self.screen.x, ly + self.screen.y);
        let Some(w) = screen::window_at(&self.windows, lx, ly) else {
            self.detect.hover_window = 0;
            self.detect.candidates = 1;
            self.detect.rect = None;
            return;
        };
        if w.hwnd != self.detect.hover_window {
            self.detect.hover_window = w.hwnd;
            self.detect.level = 0; // a new window: start again at the deepest element
        }
        let window_rect = w.bounds.to_rect();
        let screen_window = Rect::new(
            window_rect.x + self.screen.x as f64,
            window_rect.y + self.screen.y as f64,
            window_rect.width,
            window_rect.height,
        );
        let chain = self.elements.as_ref().map_or_else(
            || vec![screen_window],
            |e| e.candidates_at(w.hwnd, screen_window, sx, sy),
        );
        self.detect.candidates = chain.len();
        let chosen = detection_chooser::pick(&chain, self.detect.mode, self.detect.level)
            .unwrap_or(screen_window);
        let local = Rect::new(
            chosen.x - self.screen.x as f64,
            chosen.y - self.screen.y as f64,
            chosen.width,
            chosen.height,
        );
        self.detect.rect = Some(local.intersect(&self.bounds())).filter(|r| !r.is_empty());
    }

    /// The wheel while framing: walk the detection level (element ⇄ window).
    pub(super) fn on_detect_wheel(&mut self, delta: i32) {
        if self.framing.dragging || self.detect.rect.is_none() {
            return;
        }
        let (mode, level) = detection_chooser::wheel(
            self.detect.mode,
            self.detect.level,
            self.detect.candidates,
            delta > 0,
        );
        self.detect.mode = mode;
        self.detect.level = level;
        self.update_detect();
    }

    /// Tab: UI element ⇄ window detection, applied to the current hover.
    pub(super) fn toggle_detect_mode(&mut self) {
        self.detect.mode = detection_chooser::toggle(self.detect.mode);
        self.update_detect();
    }

    /// Space: take the highlighted window or element.
    pub(super) fn accept_detected(&mut self) {
        if let Some(r) = self.detect.rect {
            self.accept_region(r);
        }
    }

    /// Every way of choosing the area ends here: a click or drag, Space, Ctrl+A, R, a replayed
    /// snip, a preset area. A snip mode that ends in an output runs it at once.
    pub(super) fn accept_region(&mut self, r: Rect) {
        // SAFETY: releasing our own capture (a key can take the area mid-drag).
        unsafe {
            let _ = ReleaseCapture();
        }
        self.framing = Framing::default();
        self.space_held = false;
        self.enter_editing(r);
        self.finish_for_mode();
    }

    /// Ctrl+A: the cursor's monitor, then all screens, then the monitor again. While editing
    /// the region is re-applied, so the annotations keep their content.
    pub(super) fn cycle_screen_area(&mut self) {
        let bounds = self.bounds();
        let monitors: Vec<Rect> = screen::monitors()
            .iter()
            .map(|m| {
                to_local_px(&m.bounds, &self.screen)
                    .to_rect()
                    .intersect(&bounds)
            })
            .filter(|m| !m.is_empty())
            .collect();
        let monitor = selection_geometry::monitor_at(&monitors, self.cursor_local(), bounds);
        let current = (self.phase == Phase::Editing).then_some(self.selection);
        let next = selection_geometry::next_screen_rect(current, monitor, bounds, monitors.len());
        match self.phase {
            Phase::Selecting => self.accept_region(next),
            Phase::Editing => self.apply_region(next),
        }
    }

    /// W/A/S/D (and the arrows while framing): move the OS cursor, faster while the key is
    /// held. The move arrives as WM_MOUSEMOVE too, which every drag follows.
    pub(super) fn nudge_cursor(&mut self, key: Key, is_repeat: bool) {
        self.keys.nudge_repeat = if is_repeat {
            (self.keys.nudge_repeat + 1).min(MAX_NUDGE_REPEAT)
        } else {
            0
        };
        let (cx, cy) = screen::cursor_pos();
        let (dx, dy) = cursor_nudge::direction(key);
        let step = cursor_nudge::step(self.keys.nudge_repeat);
        let (x, y) = cursor_nudge::clamp(cx + dx * step, cy + dy * step, self.screen);
        if (x, y) == (cx, cy) {
            return;
        }
        // SAFETY: moving the system cursor within the virtual screen.
        if unsafe { SetCursorPos(x, y) }.is_err() {
            return;
        }
        if self.phase == Phase::Selecting && !left_button_down() {
            self.cursor = self.cursor_local();
            self.update_detect();
        }
    }

    /// Alt tap: toggle the guide lines (remembered).
    pub(super) fn toggle_guide_lines(&mut self) {
        self.guide_lines = !self.guide_lines;
        let on = self.guide_lines;
        app::update_settings(|s| s.snip_guide_lines = on);
    }
}
