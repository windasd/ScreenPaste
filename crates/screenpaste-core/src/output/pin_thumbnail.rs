//! Port of `src/ScreenPaste/Output/PinThumbnail.cs`.
//!
//! A pin's thumbnail mode (Snipaste): Shift+double-click shrinks the pin to a small square
//! showing the middle of its image, and a right-drag over the pin keeps just the dragged
//! part, where it is. Toggling back brings the whole pin back as it was, moved as far as the
//! thumbnail was dragged. Pure, so it is unit tested; screen positions are physical px.
//!
//! C#'s `Math.Round` rounds halves to even, so this uses [`f64::round_ties_even`].

use crate::geom::{Point, Rect, Size, Vector};

/// What a pin in thumbnail mode shows: `crop`, a part of the image as it is turned and
/// flipped (image px), at `scale` screen px per image px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinThumbnailView {
    pub crop: Rect,
    pub scale: f64,
}

impl PinThumbnailView {
    pub const fn new(crop: Rect, scale: f64) -> Self {
        Self { crop, scale }
    }

    /// The thumbnail's size on screen (physical px), never below one pixel.
    pub fn output_size(&self) -> (i32, i32) {
        let side = |v: f64| ((v * self.scale).round_ties_even() as i32).max(1);
        (side(self.crop.width), side(self.crop.height))
    }
}

/// The square's side bounds (`AppSettings::pin_thumbnail_size`, in px at 100% scaling).
pub const MIN_SIDE: i32 = 16;
pub const MAX_SIDE: i32 = 512;

/// A right-drag shorter than this along both axes is a click, which opens the menu.
pub const MIN_DRAG: f64 = 4.0;

/// The settings value within [`MIN_SIDE`]-[`MAX_SIDE`].
pub fn clamp_side(setting: i32) -> i32 {
    setting.clamp(MIN_SIDE, MAX_SIDE)
}

/// The largest part of an `image`-sized image with the shape of `thumb`, centred, on whole
/// pixels. Without a thumb shape, the whole image; an empty image gives an empty rect.
pub fn crop_rect(image: Size, thumb: Size) -> Rect {
    if image.is_empty() || image.width <= 0.0 || image.height <= 0.0 {
        return Rect::EMPTY;
    }
    let whole = Rect::new(0.0, 0.0, image.width, image.height);
    if thumb.is_empty() || thumb.width <= 0.0 || thumb.height <= 0.0 {
        return whole;
    }

    let aspect = thumb.width / thumb.height;
    let (w, h) = if image.width / image.height > aspect {
        (
            (image.height * aspect).round_ties_even().max(1.0),
            image.height,
        )
    } else {
        (
            image.width,
            (image.width / aspect).round_ties_even().max(1.0),
        )
    };
    Rect::new(
        ((image.width - w) / 2.0).floor(),
        ((image.height - h) / 2.0).floor(),
        w,
        h,
    )
}

/// Shift+double-click: the centred square of a `width` x `height` image (as turned) shown at
/// `side` px, or at the pin's own shorter side when it is shown smaller than that, so it
/// never grows.
pub fn square(width: i32, height: i32, zoom: f64, side: i32) -> PinThumbnailView {
    let crop = crop_rect(
        Size::new(f64::from(width.max(1)), f64::from(height.max(1))),
        Size::new(1.0, 1.0),
    );
    let shown = ((f64::from(width.min(height)) * zoom).round_ties_even() as i32).max(1);
    let target = side.min(shown).max(1);
    PinThumbnailView::new(crop, f64::from(target) / crop.width)
}

/// A right-drag over the pin (`drag`, physical px from the image's top-left) as the image px
/// it covers at `zoom`: every pixel it touches, within the `width` x `height` image, at least
/// one.
pub fn from_drag(drag: Rect, zoom: f64, width: i32, height: i32) -> Rect {
    let zoom = if zoom <= 0.0 { 1.0 } else { zoom };
    let (max_x, max_y) = (width.max(1), height.max(1));
    let left = ((drag.left() / zoom).floor() as i32).clamp(0, max_x - 1);
    let top = ((drag.top() / zoom).floor() as i32).clamp(0, max_y - 1);
    let right = ((drag.right() / zoom).ceil() as i32).clamp(left + 1, max_x);
    let bottom = ((drag.bottom() / zoom).ceil() as i32).clamp(top + 1, max_y);
    Rect::new(
        f64::from(left),
        f64::from(top),
        f64::from(right - left),
        f64::from(bottom - top),
    )
}

/// Whether the right button moved far enough to be a drag rather than a click.
pub fn is_drag(moved: Vector) -> bool {
    moved.x.abs() >= MIN_DRAG || moved.y.abs() >= MIN_DRAG
}

/// Where a `width` x `height` thumbnail goes: centred on the cursor, so a second
/// Shift+double-click finds it, but kept over the pin (`pin`, physical px).
pub fn place_at(pin: Rect, cursor: Point, width: i32, height: i32) -> Point {
    let (w, h) = (f64::from(width), f64::from(height));
    Point::new(
        clamp_tolerant(cursor.x - w / 2.0, pin.left(), pin.right() - w).round_ties_even(),
        clamp_tolerant(cursor.y - h / 2.0, pin.top(), pin.bottom() - h).round_ties_even(),
    )
}

/// Where the whole image's top-left goes when the thumbnail ends: where it was (`before`),
/// moved as far as the thumbnail moved since it came.
pub fn restore_top_left(before: Point, thumbnail_at_start: Point, thumbnail_now: Point) -> Point {
    before + (thumbnail_now - thumbnail_at_start)
}

/// A clamp whose limits may cross (a pin smaller than the thumbnail): the minimum wins.
fn clamp_tolerant(value: f64, min: f64, max: f64) -> f64 {
    if max < min || value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    //! A pin's thumbnail mode (Snipaste's Shift+double-click, and the right-drag selection
    //! thumbnail): which part of the shown image it keeps, in image px of the image as turned,
    //! how large it shows, where it sits and where the full pin comes back. Screen positions
    //! are physical px.

    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, y, w, h)
    }

    // ---------------------------------------------------------------- crop ---

    #[test]
    fn crop_rect_is_the_largest_centred_part_of_the_thumbs_shape() {
        for (image_w, image_h, thumb_w, thumb_h, expected) in [
            (200.0, 100.0, 64.0, 64.0, r(50.0, 0.0, 100.0, 100.0)), // wide image, square thumb
            (100.0, 300.0, 64.0, 64.0, r(0.0, 100.0, 100.0, 100.0)), // tall image
            (100.0, 100.0, 2.0, 1.0, r(0.0, 25.0, 100.0, 50.0)),    // square image, wide thumb
            (300.0, 150.0, 64.0, 32.0, r(0.0, 0.0, 300.0, 150.0)), // the same shape: the whole image
        ] {
            assert_eq!(
                expected,
                crop_rect(Size::new(image_w, image_h), Size::new(thumb_w, thumb_h))
            );
        }
    }

    #[test]
    fn crop_rect_stays_on_whole_pixels() {
        // 101 px to spare: the crop starts at 50, not 50.5.
        let crop = crop_rect(Size::new(201.0, 100.0), Size::new(64.0, 64.0));

        assert_eq!(r(50.0, 0.0, 100.0, 100.0), crop);
    }

    #[test]
    fn crop_rect_without_a_thumb_shape_is_the_whole_image() {
        let crop = crop_rect(Size::new(200.0, 100.0), Size::new(0.0, 0.0));

        assert_eq!(r(0.0, 0.0, 200.0, 100.0), crop);
    }

    #[test]
    fn crop_rect_of_an_empty_image_is_empty() {
        assert!(crop_rect(Size::new(0.0, 0.0), Size::new(64.0, 64.0)).is_empty());
    }

    // ---------------------------------------------------------------- square thumbnail ---

    #[test]
    fn square_shows_the_centred_square_at_the_thumbnail_side() {
        let view = square(400, 200, 1.0, 64);

        assert_eq!(r(100.0, 0.0, 200.0, 200.0), view.crop);
        assert!((0.32 - view.scale).abs() < 5e-7, "{}", view.scale);
        assert_eq!((64, 64), view.output_size());
    }

    #[test]
    fn square_never_grows_a_pin_shown_smaller_than_the_thumbnail() {
        // 100x40 at 50% shows as 50x20: the thumbnail is 20 px, not 64.
        let view = square(100, 40, 0.5, 64);

        assert_eq!(r(30.0, 0.0, 40.0, 40.0), view.crop);
        assert_eq!((20, 20), view.output_size());
    }

    #[test]
    fn output_size_rounds_and_is_never_below_one_pixel() {
        assert_eq!(
            (13, 13),
            PinThumbnailView::new(r(0.0, 0.0, 10.0, 10.0), 1.26).output_size()
        );
        assert_eq!(
            (1, 1),
            PinThumbnailView::new(r(0.0, 0.0, 2.0, 2.0), 0.1).output_size()
        );
    }

    // ---------------------------------------------------------------- selection thumbnail ---

    #[test]
    fn from_drag_takes_the_dragged_part_back_into_image_pixels() {
        // Dragged over the pin shown at 200%.
        let crop = from_drag(r(20.0, 10.0, 40.0, 30.0), 2.0, 100, 50);

        assert_eq!(r(10.0, 5.0, 20.0, 15.0), crop);
    }

    #[test]
    fn from_drag_takes_every_pixel_the_drag_touches() {
        let crop = from_drag(r(3.0, 3.0, 4.0, 4.0), 2.0, 100, 50);

        assert_eq!(r(1.0, 1.0, 3.0, 3.0), crop);
    }

    #[test]
    fn from_drag_stays_inside_the_image() {
        let crop = from_drag(r(-10.0, -10.0, 1000.0, 1000.0), 1.0, 100, 50);

        assert_eq!(r(0.0, 0.0, 100.0, 50.0), crop);
    }

    #[test]
    fn from_drag_keeps_at_least_one_pixel() {
        assert_eq!(
            r(10.0, 10.0, 1.0, 1.0),
            from_drag(r(10.0, 10.0, 0.0, 0.0), 1.0, 100, 50)
        );
        assert_eq!(
            r(99.0, 49.0, 1.0, 1.0),
            from_drag(r(100.0, 50.0, 0.0, 0.0), 1.0, 100, 50)
        );
    }

    #[test]
    fn is_drag_needs_four_pixels_along_an_axis() {
        for (dx, dy, expected) in [
            (3.0, 3.0, false),
            (-3.0, 2.0, false),
            (4.0, 0.0, true),
            (0.0, -4.0, true),
        ] {
            assert_eq!(expected, is_drag(Vector::new(dx, dy)), "({dx}, {dy})");
        }
    }

    // ---------------------------------------------------------------- placement ---

    #[test]
    fn place_at_centres_the_thumbnail_on_the_cursor() {
        let at = place_at(
            r(100.0, 100.0, 400.0, 300.0),
            Point::new(300.0, 250.0),
            64,
            64,
        );

        assert_eq!(Point::new(268.0, 218.0), at);
    }

    #[test]
    fn place_at_keeps_the_thumbnail_over_the_pin() {
        for (cx, cy, x, y) in [(105.0, 105.0, 100.0, 100.0), (495.0, 395.0, 436.0, 336.0)] {
            let at = place_at(r(100.0, 100.0, 400.0, 300.0), Point::new(cx, cy), 64, 64);

            assert_eq!(Point::new(x, y), at);
        }
    }

    #[test]
    fn restore_top_left_puts_an_unmoved_thumbnails_pin_back_where_it_was() {
        let back = restore_top_left(
            Point::new(100.0, 100.0),
            Point::new(268.0, 218.0),
            Point::new(268.0, 218.0),
        );

        assert_eq!(Point::new(100.0, 100.0), back);
    }

    #[test]
    fn restore_top_left_moves_the_pin_as_far_as_the_thumbnail_was_dragged() {
        let back = restore_top_left(
            Point::new(100.0, 100.0),
            Point::new(268.0, 218.0),
            Point::new(300.0, 200.0),
        );

        assert_eq!(Point::new(132.0, 82.0), back);
    }

    #[test]
    fn clamp_side_keeps_the_setting_in_range() {
        for (setting, expected) in [(64, 64), (0, MIN_SIDE), (100000, MAX_SIDE)] {
            assert_eq!(expected, clamp_side(setting));
        }
    }
}
