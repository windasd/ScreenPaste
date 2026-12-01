//! Thumbnail mode (C# `PinWindow.Thumbnail.cs`, Snipaste): Shift+double-click shrinks the
//! pin to a small square showing the middle of its image, centred on the cursor so the next
//! Shift+double-click finds it, and a right-drag over the pin keeps just the part dragged
//! over, where it is (a left click during the drag cancels it; a right click without a drag
//! still opens the menu). The same Shift+double-click, or the menu, brings the whole pin
//! back as it was, moved as far as the thumbnail was dragged. A thumbnail drags, fades,
//! recolours, copies, saves and closes as the pin does; a turn, a flip, a zoom or new
//! content brings the whole pin back first.

use screenpaste_core::geom::{Point, Rect, Vector};
use screenpaste_core::output::pin_thumbnail::{self, PinThumbnailView};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

use super::Pin;
use crate::app;
use crate::win::screen;

#[derive(Debug, Default)]
pub(super) struct ThumbState {
    pub(super) view: Option<PinThumbnailView>,
    /// The whole image's top-left when the thumbnail came.
    from: Point,
    /// The thumbnail's top-left when it came.
    at: Point,
    /// The cursor when the right button went down, while it is held.
    pub(super) right_drag_start: Option<Point>,
    /// A left click cancelled the right-drag: no menu on release.
    swallow_right_up: bool,
    /// The part a right-drag covers (physical px from the image's top-left).
    pub(super) marquee: Option<Rect>,
}

fn cursor() -> Point {
    let (x, y) = screen::cursor_pos();
    Point::new(f64::from(x), f64::from(y))
}

impl Pin {
    /// Shift+double-click (a plain one too when the settings say so) and the menu: into
    /// thumbnail mode, or back out of it.
    pub(super) fn toggle_thumbnail(&mut self) {
        if self.thumb.view.is_some() {
            self.exit_thumbnail();
            return;
        }
        let image = self.image_rect();
        let (w, h) = self.turned_source_size();
        let side = f64::from(pin_thumbnail::clamp_side(
            app::settings().pin_thumbnail_size,
        ));
        let side = (side * self.dpi).round_ties_even() as i32;
        let view = pin_thumbnail::square(w, h, self.state.zoom(), side);
        let (tw, th) = view.output_size();
        self.enter_thumbnail(view, pin_thumbnail::place_at(image, cursor(), tw, th));
    }

    /// Show `view` with its top-left at `top_left`.
    fn enter_thumbnail(&mut self, view: PinThumbnailView, top_left: Point) {
        if self.thumb.view.is_some() || self.closed {
            return;
        }
        self.thumb.from = self.image_rect().top_left(); // still the whole image
        self.thumb.at = top_left;
        self.thumb.view = Some(view);
        self.present(self.state, top_left);
    }

    /// The whole pin again, moved as far as the thumbnail was; nothing outside thumbnail mode.
    pub(super) fn exit_thumbnail(&mut self) {
        if self.thumb.view.is_none() {
            return;
        }
        let back = self.full_image_top_left();
        self.thumb.view = None;
        self.present(self.state, back);
    }

    /// Where the whole image's top-left is, or comes back to from the thumbnail.
    pub(super) fn full_image_top_left(&self) -> Point {
        let now = self.image_rect().top_left();
        if self.thumb.view.is_none() {
            now
        } else {
            pin_thumbnail::restore_top_left(self.thumb.from, self.thumb.at, now)
        }
    }

    // ---------------------------------------------------- selection thumbnail ---

    /// The right button starts a drag over the whole pin; on a thumbnail or during a left
    /// drag it is only the menu's.
    pub(super) fn on_right_down(&mut self) {
        self.cancel_taps();
        self.thumb.swallow_right_up = false;
        if self.thumb.view.is_some() || self.drag.busy() {
            return;
        }
        self.thumb.right_drag_start = Some(cursor());
        // SAFETY: capturing the mouse for our own window during the drag.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    pub(super) fn continue_right_drag(&mut self) {
        let Some(start) = self.thumb.right_drag_start else {
            return;
        };
        let part = self.dragged_part(start, cursor());
        if part != self.thumb.marquee {
            self.thumb.marquee = part;
            self.redraw();
        }
    }

    /// The release: after a drag the pin becomes a thumbnail of the part dragged over, at
    /// the size and place it has now, and the menu stays shut; after a click (under
    /// `MIN_DRAG` px) the menu opens.
    pub(super) fn on_right_up(&mut self) {
        self.cancel_taps();
        if self.thumb.swallow_right_up {
            self.thumb.swallow_right_up = false;
            return;
        }
        let Some(start) = self.thumb.right_drag_start else {
            self.open_menu(false);
            return;
        };
        let now = cursor();
        let part = self.dragged_part(start, now);
        self.drop_right_drag();
        if !pin_thumbnail::is_drag(now - start) {
            self.open_menu(false);
            return;
        }
        let Some(part) = part else {
            return;
        };
        let (w, h) = self.turned_source_size();
        let crop = pin_thumbnail::from_drag(part, self.state.zoom(), w, h);
        let (sx, sy) = self.display_scale();
        let at = self.image_rect().top_left() + Vector::new(crop.x * sx, crop.y * sy);
        self.enter_thumbnail(PinThumbnailView::new(crop, self.state.zoom()), at);
    }

    /// The part of the image between `start` and `now` (physical px from the image's
    /// top-left), or `None` while the button has not moved far enough to be a drag or the
    /// part misses the image.
    fn dragged_part(&self, start: Point, now: Point) -> Option<Rect> {
        if !pin_thumbnail::is_drag(now - start) {
            return None;
        }
        let image = self.image_rect();
        let origin = image.top_left().to_vector();
        let part = Rect::from_points(start - origin, now - origin).intersect(&Rect::new(
            0.0,
            0.0,
            image.width,
            image.height,
        ));
        (!part.is_empty() && part.width > 0.0 && part.height > 0.0).then_some(part)
    }

    /// A left press during a right-drag: no thumbnail, and no menu when the right button
    /// comes up. False when no right-drag is under way.
    pub(super) fn cancel_right_drag(&mut self) -> bool {
        if self.thumb.right_drag_start.is_none() {
            return false;
        }
        self.drop_right_drag();
        self.thumb.swallow_right_up = true;
        true
    }

    pub(super) fn drop_right_drag(&mut self) {
        if self.thumb.right_drag_start.take().is_none() {
            return;
        }
        if self.thumb.marquee.take().is_some() {
            self.redraw();
        }
        // SAFETY: GetCapture has no preconditions; releasing a capture this pin took.
        unsafe {
            if GetCapture() == self.hwnd && !self.drag.busy() {
                let _ = ReleaseCapture();
            }
        }
    }
}
