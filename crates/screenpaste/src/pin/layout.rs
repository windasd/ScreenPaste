//! A pin's size and place (C# `PinWindow.cs`, layout): the window is the image as turned
//! and zoomed (or a thumbnail's part of it), a one-pixel frame around it and a soft shadow
//! around the frame, all in physical px. A change keeps the image point under the anchor
//! still ([`pin_geometry::next_top_left`]); the window is read back before every change.

use std::sync::Arc;

use screenpaste_core::geom::{Matrix, PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::pin_geometry;
use screenpaste_core::output::pin_transform_state::PinTransformState;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HWND_TOPMOST, IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos,
};

use super::Pin;

/// The frame around the image, outside it (C# `FramePx`).
pub(super) const FRAME_PX: i32 = 1;
/// The soft shadow around the frame, at 100% scaling.
const SHADOW_DIP: f64 = 8.0;
/// The largest window a pin is drawn into: Direct2D's usual bitmap limit along a side, and
/// a pixel budget that keeps the layered window's bitmap within a few hundred MB.
const MAX_WINDOW_SIDE: f64 = 16_384.0;
const MAX_WINDOW_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;
const DEFAULT_DPI: f64 = 96.0;

/// The shadow's width in physical px at `scale` (physical px per DIP).
pub(super) fn margin_at(scale: f64) -> i32 {
    (SHADOW_DIP * scale).round() as i32
}

/// Physical px per DIP for a window; 1 when Windows cannot say.
pub(super) fn window_scale(hwnd: HWND) -> f64 {
    // SAFETY: GetDpiForWindow only reads the window's DPI.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        f64::from(dpi) / DEFAULT_DPI
    }
}

/// The largest zoom at which a `width` x `height` image still fits the window limits with
/// `chrome` px (frame and shadow) on every side.
pub(super) fn max_zoom_for(width: i32, height: i32, chrome: i32) -> f64 {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let room = (MAX_WINDOW_SIDE - 2.0 * f64::from(chrome)).max(1.0);
    let by_side = (room / w).min(room / h);
    let by_area = (MAX_WINDOW_PIXELS / (w * h)).sqrt();
    by_side.min(by_area)
}

/// `state` with its zoom lowered to [`max_zoom_for`] when it would make the window too
/// large to draw; as it is otherwise.
pub(super) fn fit_zoom(
    state: PinTransformState,
    width: i32,
    height: i32,
    chrome: i32,
) -> PinTransformState {
    let limit = max_zoom_for(width, height, chrome);
    if state.zoom() > limit {
        state.with_zoom(limit)
    } else {
        state
    }
}

/// Where a `width` x `height` source image lands in the window: turned and flipped by
/// `orientation`, moved back to the origin, scaled by (`sx`, `sy`) screen px per image px,
/// with the (turned) image point `crop` at `origin` (the viewport's top-left).
pub(super) fn image_transform(
    orientation: &Matrix,
    width: f64,
    height: f64,
    scale: (f64, f64),
    origin: Point,
    crop: Point,
) -> Matrix {
    let (sx, sy) = scale;
    let turned = Rect::new(0.0, 0.0, width, height).transform(orientation);
    orientation
        .then(&Matrix::translation(-turned.x, -turned.y))
        .then(&Matrix::scaling(sx, sy))
        .then(&Matrix::translation(
            origin.x - crop.x * sx,
            origin.y - crop.y * sy,
        ))
}

/// C#'s `(int)Math.Round(v)`: halves to even.
pub(super) fn round_px(v: f64) -> i32 {
    v.round_ties_even() as i32
}

impl Pin {
    /// The shadow's width in physical px.
    pub(super) fn margin(&self) -> i32 {
        margin_at(self.dpi)
    }

    /// From the window's edge to the image: the shadow and the frame.
    pub(super) fn inset(&self) -> i32 {
        self.margin() + FRAME_PX
    }

    /// The pinned image's size as it came.
    pub(super) fn source_size(&self) -> (i32, i32) {
        (
            self.content.image.width() as i32,
            self.content.image.height() as i32,
        )
    }

    pub(super) fn is_visible(&self) -> bool {
        // SAFETY: querying our own window.
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    /// The window's rect on screen (shadow included), once it has been placed.
    pub(super) fn window_bounds(&self) -> Option<PixelRect> {
        if !self.placed || self.closed {
            return None;
        }
        let mut r = RECT::default();
        // SAFETY: r is a valid out pointer; the window is ours.
        unsafe { GetWindowRect(self.hwnd, &mut r) }.ok()?;
        Some(PixelRect::from_ltrb(r.left, r.top, r.right, r.bottom))
    }

    /// Where the pin is on screen (physical px), frame included and shadow left out; empty
    /// before it is placed. What snapping, hit testing and the border handles measure.
    pub(super) fn screen_rect(&self) -> Rect {
        match self.window_bounds() {
            Some(r) => {
                let m = f64::from(self.margin());
                r.to_rect().inflate(-m, -m)
            }
            None => Rect::EMPTY,
        }
    }

    /// Where the image (or the thumbnail) is now (physical screen px): read back from the
    /// window, which may have been dragged, or where it goes before it is first shown.
    pub(super) fn image_rect(&self) -> Rect {
        let (w, h) = self.shown_size();
        let (w, h) = (f64::from(w), f64::from(h));
        match self.window_bounds() {
            Some(r) => {
                let inset = self.inset();
                Rect::new(f64::from(r.x + inset), f64::from(r.y + inset), w, h)
            }
            None => Rect::new(self.start.x, self.start.y, w, h),
        }
    }

    pub(super) fn output_size(&self, state: &PinTransformState) -> (i32, i32) {
        let (w, h) = self.source_size();
        pin_geometry::output_pixel_size(w, h, state.rotation(), state.zoom())
    }

    /// What the window shows (physical px, frame and shadow excluded): the image as turned
    /// and zoomed, or the thumbnail.
    pub(super) fn shown_size(&self) -> (i32, i32) {
        match &self.thumb.view {
            Some(view) => view.output_size(),
            None => self.output_size(&self.state),
        }
    }

    /// The image's size as turned, in image px.
    pub(super) fn turned_source_size(&self) -> (i32, i32) {
        let (w, h) = self.source_size();
        if self.state.quarter_turned() {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Screen px per image px along each screen axis as the pin shows it now: at its zoom,
    /// or at a thumbnail's scale.
    pub(super) fn display_scale(&self) -> (f64, f64) {
        let (w, h) = self.source_size();
        let zoom = self.thumb.view.map_or(self.state.zoom(), |v| v.scale);
        pin_geometry::pixel_scale(w, h, self.state.rotation(), zoom)
    }

    /// Change to `next`. A new zoom keeps the image point at `anchor` (physical screen px)
    /// still; a quarter turn keeps the centre. A thumbnail shows a part of the image as it
    /// is turned, at its own size, so a turn, a flip or a zoom brings the whole pin back
    /// first; opacity and effects keep it.
    pub(super) fn apply(&mut self, next: PinTransformState, anchor: Point) {
        let (w, h) = self.source_size();
        let next = fit_zoom(next, w, h, self.inset());
        if next == self.state || self.closed {
            return;
        }
        if self.thumb.view.is_some() && self.reshapes(&next) {
            self.exit_thumbnail();
        }
        let (out_w, out_h) = self.output_size(&next);
        let quarter_turn = next.quarter_turned() != self.state.quarter_turned();
        let top_left = pin_geometry::next_top_left(
            self.image_rect(),
            anchor,
            self.state.zoom(),
            next.zoom(),
            out_w,
            out_h,
            quarter_turn,
        );
        self.present(next, top_left);
    }

    /// A change from a key or the menu: a zoom stays centred.
    pub(super) fn apply_centered(&mut self, next: PinTransformState) {
        let centre = self.image_rect().center();
        self.apply(next, centre);
    }

    fn reshapes(&self, next: &PinTransformState) -> bool {
        next.zoom() != self.state.zoom()
            || next.rotation() != self.state.rotation()
            || next.flip_horizontal() != self.state.flip_horizontal()
            || next.flip_vertical() != self.state.flip_vertical()
    }

    /// Show `next` with the image's (or the thumbnail's) top-left at `image_top_left`
    /// (physical screen px), above the other topmost windows.
    pub(super) fn present(&mut self, next: PinTransformState, image_top_left: Point) {
        if self.closed {
            return;
        }
        let (w, h) = self.source_size();
        self.state = fit_zoom(next, w, h, self.inset());
        let (shown_w, shown_h) = self.shown_size();
        let inset = self.inset();
        let bounds = PixelRect::new(
            round_px(image_top_left.x) - inset,
            round_px(image_top_left.y) - inset,
            shown_w + 2 * inset,
            shown_h + 2 * inset,
        );
        self.render_window(bounds);
        // SAFETY: raising our own window within the topmost band, without activating it.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        self.placed = true;
    }

    /// Draw the pin again where it is (its frame, shadow or flash changed).
    pub(super) fn redraw(&mut self) {
        if let Some(bounds) = self.window_bounds() {
            self.render_window(bounds);
        }
    }

    /// Put the frame's top-left (shadow left out) at `frame_top_left`.
    pub(super) fn move_window_to(&mut self, frame_top_left: Point) {
        if self.closed || !self.placed {
            return;
        }
        let m = self.margin();
        // SAFETY: moving our own window without resizing or activating it.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                round_px(frame_top_left.x) - m,
                round_px(frame_top_left.y) - m,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.sync_dpi();
    }

    /// Move the window by (`dx`, `dy`) from where it is now.
    pub(super) fn move_window_by(&mut self, dx: i32, dy: i32) {
        let frame = self.screen_rect();
        if frame.is_empty() {
            return;
        }
        self.move_window_to(Point::new(frame.x + f64::from(dx), frame.y + f64::from(dy)));
    }

    /// Moved onto a monitor with another scale. Windows says so with WM_DPICHANGED, which
    /// a drag's own move can send while the pin is busy (and so goes unheard), so a move
    /// and a refresh check too. The pin is authored in physical px: the image stays where it
    /// is and keeps its size; only the shadow follows the new scale. The redrawn window does
    /// not check again, so a pin on the border of two monitors cannot bounce between them.
    pub(super) fn sync_dpi(&mut self) {
        let scale = window_scale(self.hwnd);
        if (scale - self.dpi).abs() > f64::EPSILON {
            self.rescale(scale);
        }
    }

    pub(super) fn on_dpi_changed(&mut self, dpi: u32) {
        if dpi != 0 {
            self.rescale(f64::from(dpi) / DEFAULT_DPI);
        }
    }

    fn rescale(&mut self, scale: f64) {
        if (scale - self.dpi).abs() <= f64::EPSILON || self.closed {
            return;
        }
        let top_left = self.image_rect().top_left();
        self.dpi = scale;
        if self.placed {
            self.present(self.state, top_left);
        }
    }

    /// The image with the state's effects, kept until they change.
    pub(super) fn effected(&mut self) -> Arc<BgraImage> {
        let (gray, invert) = (self.state.grayscale(), self.state.invert());
        if !gray && !invert {
            return Arc::clone(&self.content.image);
        }
        if let Some((g, i, image)) = &self.effected {
            if (*g, *i) == (gray, invert) {
                return Arc::clone(image);
            }
        }
        let image = self.state.effects(&self.content.image);
        self.effected = Some((gray, invert, Arc::clone(&image)));
        image
    }

    /// What copy, save and print take: the image as the pin shows it, at its own
    /// resolution (C# `RenderedImage`).
    pub(super) fn rendered_image(&mut self) -> Arc<BgraImage> {
        let effected = self.effected();
        self.state.orient(&effected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
    }

    #[test]
    fn an_unturned_image_at_100_percent_only_moves_to_the_viewport() {
        let m = image_transform(
            &Matrix::IDENTITY,
            40.0,
            30.0,
            (1.0, 1.0),
            Point::new(9.0, 9.0),
            Point::ORIGIN,
        );

        assert!(approx(m.transform(Point::ORIGIN), Point::new(9.0, 9.0)));
        assert!(approx(
            m.transform(Point::new(40.0, 30.0)),
            Point::new(49.0, 39.0)
        ));
    }

    #[test]
    fn a_quarter_turn_puts_the_top_left_pixel_at_the_top_right() {
        let turned = PinTransformState::IDENTITY.rotate_clockwise();

        let m = image_transform(
            &turned.orientation(),
            4.0,
            2.0,
            (1.0, 1.0),
            Point::ORIGIN,
            Point::ORIGIN,
        );

        // The 4x2 image shows 2 wide and 4 tall; its top-left corner is now top-right.
        assert!(approx(m.transform(Point::ORIGIN), Point::new(2.0, 0.0)));
        assert!(approx(
            m.transform(Point::new(4.0, 2.0)),
            Point::new(0.0, 4.0)
        ));
    }

    #[test]
    fn a_zoomed_thumbnail_shifts_its_crop_to_the_viewport() {
        let m = image_transform(
            &Matrix::IDENTITY,
            100.0,
            100.0,
            (2.0, 2.0),
            Point::new(5.0, 5.0),
            Point::new(10.0, 20.0),
        );

        assert!(approx(
            m.transform(Point::new(10.0, 20.0)),
            Point::new(5.0, 5.0)
        ));
        assert!(approx(
            m.transform(Point::new(11.0, 21.0)),
            Point::new(7.0, 7.0)
        ));
    }

    #[test]
    fn zoom_is_capped_so_the_window_stays_drawable() {
        let big = PinTransformState::IDENTITY.with_zoom(8.0);

        let fitted = fit_zoom(big, 4000, 3000, 9);

        let (w, h) = (4000.0 * fitted.zoom(), 3000.0 * fitted.zoom());
        assert!(fitted.zoom() < 8.0);
        assert!(w + 18.0 <= MAX_WINDOW_SIDE + 1.0);
        assert!(w * h <= MAX_WINDOW_PIXELS + 1.0);
    }

    #[test]
    fn a_zoom_within_the_limits_is_kept() {
        let state = PinTransformState::IDENTITY.with_zoom(2.0);

        assert_eq!(fit_zoom(state, 800, 600, 9), state);
    }

    #[test]
    fn the_shadow_scales_with_the_monitor() {
        assert_eq!(margin_at(1.0), 8);
        assert_eq!(margin_at(1.5), 12);
        assert_eq!(margin_at(2.0), 16);
    }

    #[test]
    fn rounding_matches_csharp_math_round() {
        assert_eq!(round_px(2.5), 2);
        assert_eq!(round_px(3.5), 4);
        assert_eq!(round_px(-2.5), -2);
    }
}
