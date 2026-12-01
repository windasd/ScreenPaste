//! Port of `src/ScreenPaste/Output/PinGeometry.cs`.
//!
//! A pin's size and place on screen, in physical px. The window shows the image turned and
//! zoomed ([`PinTransformState`]); a zoom keeps the image point under the cursor where it is
//! (Snipaste's wheel zoom), a quarter turn keeps the centre. Pure, so it is unit tested;
//! PinWindow reads its real position back from the window before every change, since it may
//! have been dragged since.
//!
//! C#'s `Math.Round` rounds halves to even, so this uses [`f64::round_ties_even`].
//!
//! [`PinTransformState`]: crate::output::pin_transform_state::PinTransformState

use crate::geom::{Point, Rect};

/// The shown image's size: the sides swap on a quarter turn, then scale by the zoom, rounded
/// to whole pixels and never below one.
pub fn output_pixel_size(width: i32, height: i32, rotation: i32, zoom: f64) -> (i32, i32) {
    let (w, h) = turned(width, height, rotation);
    (scaled_side(w, zoom), scaled_side(h, zoom))
}

/// Screen px per image px along each screen axis, so the turned image fills the rounded
/// [`output_pixel_size`] exactly (the zoom, give or take the rounding).
pub fn pixel_scale(width: i32, height: i32, rotation: i32, zoom: f64) -> (f64, f64) {
    let (w, h) = turned(width.max(1), height.max(1), rotation);
    let (out_w, out_h) = output_pixel_size(width, height, rotation, zoom);
    (
        f64::from(out_w) / f64::from(w),
        f64::from(out_h) / f64::from(h),
    )
}

/// The pin's rect after zooming from `old_zoom` to `new_zoom`, keeping the image point under
/// `cursor` in place. A cursor outside the pin (a key press, or the wheel reaching a pin that
/// is not under it) anchors at the nearest point of its edge instead.
pub fn zoom_at(window: Rect, cursor: Point, old_zoom: f64, new_zoom: f64) -> Rect {
    if window.is_empty() || old_zoom <= 0.0 || new_zoom <= 0.0 || old_zoom == new_zoom {
        return window;
    }

    let ratio = new_zoom / old_zoom;
    let ax = clamp(cursor.x, window.left(), window.right());
    let ay = clamp(cursor.y, window.top(), window.bottom());
    Rect::new(
        ax - (ax - window.x) * ratio,
        ay - (ay - window.y) * ratio,
        window.width * ratio,
        window.height * ratio,
    )
}

/// A `width` x `height` rect with the same centre as `window`: where a pin goes when a
/// quarter turn swaps its sides.
pub fn recentre(window: Rect, width: i32, height: i32) -> Rect {
    let (cx, cy) = (
        window.x + window.width / 2.0,
        window.y + window.height / 2.0,
    );
    let (w, h) = (f64::from(width), f64::from(height));
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

/// Where the image's top-left goes when the pin changes to a `width` x `height` output: a
/// zoom keeps the image point at `anchor` still ([`zoom_at`]), a quarter turn keeps the
/// centre ([`recentre`]). Only a turn recentres: recentring a zoom on the rounded size would
/// move the anchored point by up to half a pixel a step.
pub fn next_top_left(
    window: Rect,
    anchor: Point,
    old_zoom: f64,
    new_zoom: f64,
    width: i32,
    height: i32,
    quarter_turn: bool,
) -> Point {
    let zoomed = zoom_at(window, anchor, old_zoom, new_zoom);
    if quarter_turn {
        recentre(zoomed, width, height).top_left()
    } else {
        zoomed.top_left()
    }
}

/// Where a pasted pin's image goes: its top-left at `cursor`, moved back onto `monitor`
/// where it would run off the right or bottom; one larger than the monitor starts at its
/// top-left.
pub fn paste_at(cursor: Point, width: i32, height: i32, monitor: Rect) -> Point {
    let x = monitor
        .left()
        .max(cursor.x.min(monitor.right() - f64::from(width)));
    let y = monitor
        .top()
        .max(cursor.y.min(monitor.bottom() - f64::from(height)));
    Point::new(x, y)
}

/// The image pixel the pin shows at `offset` (physical px from the shown part's top-left),
/// in px of the image as turned, for the pin's loupe: the shown part is `shown` (the whole
/// image, or a thumbnail's crop) at `scale_x` x `scale_y` screen px per image px. `None` off
/// it.
pub fn pixel_at(offset: Point, scale_x: f64, scale_y: f64, shown: Rect) -> Option<(i32, i32)> {
    if shown.is_empty() || scale_x <= 0.0 || scale_y <= 0.0 || offset.x < 0.0 || offset.y < 0.0 {
        return None;
    }
    let x = (offset.x / scale_x).floor() as i32;
    let y = (offset.y / scale_y).floor() as i32;
    if f64::from(x) >= shown.width || f64::from(y) >= shown.height {
        return None;
    }
    Some((x + shown.x as i32, y + shown.y as i32))
}

/// Where a `width` x `height` loupe goes: `gap` px below and right of the cursor, flipped to
/// the other side near the right or bottom of `monitor`, and never off it (as the capture's).
pub fn loupe_at(cursor: Point, width: f64, height: f64, monitor: Rect, gap: f64) -> Point {
    let mut x = cursor.x + gap;
    if x + width > monitor.right() {
        x = cursor.x - gap - width;
    }
    let mut y = cursor.y + gap;
    if y + height > monitor.bottom() {
        y = cursor.y - gap - height;
    }
    Point::new(
        clamp_tolerant(x, monitor.left(), monitor.right() - width),
        clamp_tolerant(y, monitor.top(), monitor.bottom() - height),
    )
}

fn scaled_side(side: i32, zoom: f64) -> i32 {
    ((f64::from(side) * zoom).round_ties_even() as i32).max(1)
}

/// C#'s `Math.Clamp` for limits in order, without panicking on NaN.
fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// A clamp whose limits may cross (an area smaller than the thing kept in it): the minimum
/// wins.
fn clamp_tolerant(value: f64, min: f64, max: f64) -> f64 {
    if max < min {
        min
    } else {
        clamp(value, min, max)
    }
}

fn turned(width: i32, height: i32, rotation: i32) -> (i32, i32) {
    if rotation % 180 == 0 {
        (width, height)
    } else {
        (height, width)
    }
}

#[cfg(test)]
mod tests {
    //! Where a pin sits and how big it is, in physical screen px: the image's size once turned
    //! and zoomed, and the rect a zoom moves it to so the image point under the cursor stays
    //! put (Snipaste's wheel zoom), or a quarter turn so the centre does.

    use super::*;

    const WINDOW: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);

    fn assert_close(expected: f64, actual: f64, decimals: i32) {
        let tolerance = 0.5 * 10f64.powi(-decimals);
        assert!(
            (expected - actual).abs() <= tolerance,
            "expected {expected}, got {actual}"
        );
    }

    // ---------------------------------------------------------------- output size ---

    #[test]
    fn output_pixel_size_swaps_the_sides_on_a_quarter_turn() {
        for (rotation, width, height) in [
            (0, 200, 100),
            (90, 100, 200),
            (180, 200, 100),
            (270, 100, 200),
        ] {
            assert_eq!(
                (width, height),
                output_pixel_size(200, 100, rotation, 1.0),
                "rotation {rotation}"
            );
        }
    }

    #[test]
    fn output_pixel_size_scales_by_the_zoom() {
        assert_eq!((300, 150), output_pixel_size(200, 100, 0, 1.5));
        assert_eq!((50, 100), output_pixel_size(200, 100, 90, 0.5));
    }

    #[test]
    fn output_pixel_size_is_never_below_one_pixel() {
        assert_eq!((1, 1), output_pixel_size(3, 3, 0, 0.1));
    }

    #[test]
    fn pixel_scale_fills_the_rounded_output_exactly() {
        // Arrange: 201x101 turned a quarter and halved shows as 50x100 (rounded).
        let (w, h) = output_pixel_size(201, 101, 90, 0.5);

        // Act
        let (sx, sy) = pixel_scale(201, 101, 90, 0.5);

        // Assert: the turned image (101 wide, 201 tall) is stretched onto exactly that.
        assert_close(f64::from(w), 101.0 * sx, 9);
        assert_close(f64::from(h), 201.0 * sy, 9);
    }

    // ---------------------------------------------------------------- zoom at ---

    #[test]
    fn zoom_at_keeps_the_image_point_under_the_cursor_still() {
        // Arrange: the cursor a quarter of the way in on both axes.
        let cursor = Point::new(150.0, 125.0);

        // Act
        let zoomed = zoom_at(WINDOW, cursor, 1.0, 2.0);

        // Assert
        assert_eq!(Rect::new(50.0, 75.0, 400.0, 200.0), zoomed);
        assert_close(0.25, (cursor.x - zoomed.x) / zoomed.width, 10);
        assert_close(0.25, (cursor.y - zoomed.y) / zoomed.height, 10);
    }

    #[test]
    fn zoom_at_zooming_out_shrinks_towards_the_cursor() {
        let zoomed = zoom_at(WINDOW, Point::new(300.0, 200.0), 2.0, 1.0);

        assert_eq!(Rect::new(200.0, 150.0, 100.0, 50.0), zoomed);
    }

    #[test]
    fn zoom_at_with_the_cursor_left_of_the_pin_keeps_the_left_edge() {
        let zoomed = zoom_at(WINDOW, Point::new(0.0, 150.0), 1.0, 2.0);

        assert_eq!(100.0, zoomed.x);
        assert_eq!(50.0, zoomed.y);
        assert_eq!(400.0, zoomed.width);
    }

    #[test]
    fn zoom_at_with_the_cursor_beyond_a_corner_keeps_that_corner() {
        let zoomed = zoom_at(WINDOW, Point::new(5000.0, 5000.0), 1.0, 0.5);

        assert_eq!(WINDOW.bottom_right(), zoomed.bottom_right());
        assert_eq!(100.0, zoomed.width);
    }

    #[test]
    fn zoom_at_the_same_zoom_leaves_the_pin_where_it_is() {
        assert_eq!(WINDOW, zoom_at(WINDOW, Point::new(130.0, 140.0), 1.5, 1.5));
    }

    #[test]
    fn zoom_at_from_no_zoom_leaves_the_pin_where_it_is() {
        assert_eq!(WINDOW, zoom_at(WINDOW, Point::new(130.0, 140.0), 0.0, 2.0));
    }

    // ---------------------------------------------------------------- recentre ---

    #[test]
    fn recentre_keeps_the_centre() {
        let turned = recentre(WINDOW, 100, 200);

        assert_eq!(Rect::new(150.0, 50.0, 100.0, 200.0), turned);
        assert_eq!(Point::new(200.0, 150.0), turned.center());
    }

    #[test]
    fn recentre_the_same_size_keeps_the_top_left() {
        assert_eq!(WINDOW, recentre(WINDOW, 200, 100));
    }

    // ---------------------------------------------------------------- next top-left ---

    #[test]
    fn next_top_left_a_zoom_at_the_top_left_keeps_the_top_left_exactly() {
        // 6 px at 110% would be 6.6 px but rounds to 6: recentring on the rounded size would
        // move the top-left by 0.3 px, a drift that adds up over the wheel notches.
        let window = Rect::new(100.0, 100.0, 6.0, 6.0);

        let top_left = next_top_left(window, window.top_left(), 1.1, 1.21, 6, 6, false);

        assert_eq!(Point::new(100.0, 100.0), top_left);
    }

    #[test]
    fn next_top_left_a_zoom_at_the_cursor_keeps_the_image_point_under_it() {
        let top_left = next_top_left(WINDOW, Point::new(150.0, 120.0), 1.0, 2.0, 400, 200, false);

        assert_eq!(Point::new(50.0, 80.0), top_left);
    }

    #[test]
    fn next_top_left_a_quarter_turn_keeps_the_centre() {
        let top_left = next_top_left(WINDOW, Point::new(0.0, 0.0), 1.0, 1.0, 100, 200, true);

        assert_eq!(Point::new(150.0, 50.0), top_left);
    }

    #[test]
    fn next_top_left_no_zoom_no_turn_leaves_the_pin_where_it_is() {
        let top_left = next_top_left(WINDOW, Point::new(130.0, 140.0), 1.5, 1.5, 200, 100, false);

        assert_eq!(WINDOW.top_left(), top_left);
    }

    // ---------------------------------------------------------------- pasted pin ---

    const MONITOR: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn paste_at_puts_the_images_top_left_at_the_cursor() {
        assert_eq!(
            Point::new(500.0, 300.0),
            paste_at(Point::new(500.0, 300.0), 200, 100, MONITOR)
        );
    }

    #[test]
    fn paste_at_near_the_right_and_bottom_moves_the_image_back_on_the_monitor() {
        assert_eq!(
            Point::new(1720.0, 980.0),
            paste_at(Point::new(1900.0, 1050.0), 200, 100, MONITOR)
        );
    }

    #[test]
    fn paste_at_an_image_larger_than_the_monitor_starts_at_its_top_left() {
        assert_eq!(
            Point::new(0.0, 0.0),
            paste_at(Point::new(800.0, 600.0), 4000, 3000, MONITOR)
        );
    }

    #[test]
    fn paste_at_keeps_to_a_monitor_left_of_the_primary() {
        let left = Rect::new(-1920.0, 0.0, 1920.0, 1080.0);

        assert_eq!(
            Point::new(-200.0, 50.0),
            paste_at(Point::new(-10.0, 50.0), 200, 100, left)
        );
    }

    // ---------------------------------------------------------------- loupe ---

    const WHOLE_IMAGE: Rect = Rect::new(0.0, 0.0, 100.0, 50.0);

    #[test]
    fn pixel_at_finds_the_image_pixel_under_a_point_of_the_pin() {
        // Shown at 200%.
        for (x, y, px, py) in [(0.0, 0.0, 0, 0), (5.0, 3.0, 2, 1), (199.5, 99.0, 99, 49)] {
            assert_eq!(
                Some((px, py)),
                pixel_at(Point::new(x, y), 2.0, 2.0, WHOLE_IMAGE),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn pixel_at_off_the_shown_image_is_none() {
        for (x, y) in [(200.0, 0.0), (0.0, 100.0), (-0.5, 10.0)] {
            assert_eq!(
                None,
                pixel_at(Point::new(x, y), 2.0, 2.0, WHOLE_IMAGE),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn pixel_at_in_a_thumbnail_counts_from_its_crop() {
        // The thumbnail shows image px (30,10)-(50,30) at 300%.
        assert_eq!(
            Some((31, 12)),
            pixel_at(
                Point::new(4.0, 7.0),
                3.0,
                3.0,
                Rect::new(30.0, 10.0, 20.0, 20.0)
            )
        );
    }

    #[test]
    fn loupe_at_sits_below_and_right_of_the_cursor() {
        assert_eq!(
            Point::new(520.0, 320.0),
            loupe_at(Point::new(500.0, 300.0), 180.0, 200.0, MONITOR, 20.0)
        );
    }

    #[test]
    fn loupe_at_near_the_right_and_bottom_flips_to_the_other_side() {
        assert_eq!(
            Point::new(1700.0, 840.0),
            loupe_at(
                Point::new(1900.0, 1080.0 - 20.0),
                180.0,
                200.0,
                MONITOR,
                20.0
            )
        );
    }

    #[test]
    fn loupe_at_never_leaves_the_monitor() {
        // A monitor too small to flip into: kept to its top-left.
        let small = Rect::new(0.0, 0.0, 200.0, 150.0);

        assert_eq!(
            Point::new(0.0, 0.0),
            loupe_at(Point::new(100.0, 75.0), 180.0, 200.0, small, 20.0)
        );
    }
}
