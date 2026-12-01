//! Annotation geometry, in region-local px (C# `ShapeConstraints.cs`): Shift turns a
//! rectangle, ellipse, blur or magnifier drag into a square (a circle for the ellipse), and
//! Shift+wheel scales a selected rectangle or ellipse about its centre. Unlike
//! [`crate::editor::selection_geometry::square`] the square is not held on the screenshot:
//! annotations may run past the region, which clips them.

use crate::geom::{Point, Rect};

/// The square a Shift+drag from `start` to `p` frames: the longer of the two drag
/// distances on both axes, in the drag's direction.
pub fn square(start: Point, p: Point) -> Rect {
    let (dx, dy) = (p.x - start.x, p.y - start.y);
    let side = dx.abs().max(dy.abs());
    Rect::new(
        if dx >= 0.0 { start.x } else { start.x - side },
        if dy >= 0.0 { start.y } else { start.y - side },
        side,
        side,
    )
}

/// The rectangle a drag frames: the square when `square` (Shift held), else the plain
/// rectangle between the two points.
pub fn frame(start: Point, p: Point, square: bool) -> Rect {
    if square {
        self::square(start, p)
    } else {
        Rect::from_points(start, p)
    }
}

/// `rect` scaled by `factor` about its centre. Shrinking stops once the shorter side
/// reaches `min_size`, keeping the aspect ratio, so a shape already that small does not
/// shrink at all; growing always works.
pub fn scale_about(rect: Rect, factor: f64, min_size: f64) -> Rect {
    if factor <= 0.0 || rect.is_empty() {
        return rect;
    }

    let shortest = rect.width.min(rect.height);
    let factor = if factor < 1.0 {
        if shortest > 0.0 {
            factor.max((min_size / shortest).min(1.0))
        } else {
            1.0
        }
    } else {
        factor
    };
    if factor == 1.0 {
        return rect;
    }

    let (w, h) = (rect.width * factor, rect.height * factor);
    let c = rect.center();
    Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from ShapeConstraintsTests.cs.

    const START: Point = Point::new(100.0, 100.0);
    const BOX: Rect = Rect::new(100.0, 200.0, 40.0, 20.0);
    const MIN_SIZE: f64 = 4.0;

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 5e-10, "{actual} != {expected}");
    }

    // ------------------------------------------------------------ square ---

    #[test]
    fn square_takes_the_longer_side_in_every_quadrant() {
        for (px, py, x, y) in [
            (160.0, 130.0, 100.0, 100.0), // down-right: grows from the start corner
            (40.0, 130.0, 40.0, 100.0),   // down-left
            (160.0, 70.0, 100.0, 40.0),   // up-right
            (40.0, 70.0, 40.0, 40.0),     // up-left
        ] {
            let r = square(START, Point::new(px, py));

            assert_eq!(r, Rect::new(x, y, 60.0, 60.0), "({px}, {py})");
        }
    }

    #[test]
    fn square_uses_the_vertical_distance_when_it_is_longer() {
        let r = square(START, Point::new(110.0, 180.0));

        assert_eq!(r, Rect::new(100.0, 100.0, 80.0, 80.0));
    }

    #[test]
    fn square_with_no_movement_is_empty_at_the_start() {
        assert_eq!(square(START, START), Rect::new(100.0, 100.0, 0.0, 0.0));
    }

    #[test]
    fn frame_without_the_square_constraint_is_the_plain_drag_rectangle() {
        let r = frame(START, Point::new(40.0, 130.0), false);

        assert_eq!(r, Rect::new(40.0, 100.0, 60.0, 30.0));
    }

    #[test]
    fn frame_with_the_square_constraint_is_the_square() {
        let p = Point::new(40.0, 130.0);

        assert_eq!(frame(START, p, true), square(START, p));
    }

    // ------------------------------------------------------------ scale_about ---

    #[test]
    fn scale_about_grows_about_the_centre() {
        let r = scale_about(BOX, 1.5, MIN_SIZE);

        assert_close(r.width, 60.0);
        assert_close(r.height, 30.0);
        assert_eq!(r.center(), BOX.center());
    }

    #[test]
    fn scale_about_shrinks_about_the_centre() {
        let r = scale_about(BOX, 0.5, MIN_SIZE);

        assert_close(r.width, 20.0);
        assert_close(r.height, 10.0);
        assert_eq!(r.center(), BOX.center());
    }

    #[test]
    fn scale_about_stops_shrinking_at_the_minimum_size_keeping_the_aspect() {
        let r = scale_about(BOX, 0.1, MIN_SIZE);

        assert_close(r.height, MIN_SIZE);
        assert_close(r.width, MIN_SIZE * 2.0);
        assert_eq!(r.center(), BOX.center());
    }

    #[test]
    fn scale_about_leaves_a_shape_already_at_the_minimum() {
        let small = Rect::new(10.0, 10.0, 30.0, 3.0);

        assert_eq!(scale_about(small, 0.9, MIN_SIZE), small);
    }

    #[test]
    fn scale_about_can_still_grow_a_shape_below_the_minimum() {
        let small = Rect::new(10.0, 10.0, 30.0, 3.0);

        let r = scale_about(small, 2.0, MIN_SIZE);

        assert_close(r.width, 60.0);
        assert_close(r.height, 6.0);
    }

    #[test]
    fn scale_about_ignores_a_non_positive_factor() {
        for factor in [0.0, -1.0] {
            assert_eq!(scale_about(BOX, factor, MIN_SIZE), BOX, "{factor}");
        }
    }
}
