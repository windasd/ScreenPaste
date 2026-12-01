//! Port of `src/ScreenPaste/Output/PinHitTest.cs`.
//!
//! Which pin is under a point, for the click-through hotkey: the pins' window rects in
//! physical screen px, topmost first, and the first that contains the point. The left and
//! top edges are inside a rect, the right and bottom ones outside, as GetWindowRect has it.
//! Pure, so it is unit tested.

use crate::geom::{Point, Rect};

/// The index of the topmost rect containing `point`, or `None`.
pub fn find(rects_in_z_order: &[Rect], point: Point) -> Option<usize> {
    rects_in_z_order.iter().position(|r| {
        !r.is_empty()
            && point.x >= r.left()
            && point.x < r.right()
            && point.y >= r.top()
            && point.y < r.bottom()
    })
}

#[cfg(test)]
mod tests {
    //! Which pin is under the cursor for the click-through hotkey: the pins' window rects in
    //! physical screen px, topmost first. The topmost one containing the point wins; the left
    //! and top edges belong to a rect and the right and bottom ones do not, as with
    //! GetWindowRect.

    use super::*;

    const FRONT: Rect = Rect::new(100.0, 100.0, 200.0, 100.0); // 100-300 x 100-200
    const BACK: Rect = Rect::new(150.0, 50.0, 400.0, 300.0); // 150-550 x 50-350

    #[test]
    fn the_point_over_both_finds_the_topmost() {
        assert_eq!(Some(0), find(&[FRONT, BACK], Point::new(200.0, 150.0)));
        assert_eq!(Some(0), find(&[BACK, FRONT], Point::new(200.0, 150.0)));
    }

    #[test]
    fn the_point_over_the_back_one_only_finds_it() {
        assert_eq!(Some(1), find(&[FRONT, BACK], Point::new(400.0, 300.0)));
    }

    #[test]
    fn the_left_and_top_edges_are_inside() {
        for (x, y) in [
            (100.0, 100.0), // top-left corner
            (299.0, 199.0), // last pixel inside
        ] {
            assert_eq!(Some(0), find(&[FRONT], Point::new(x, y)), "({x}, {y})");
        }
    }

    #[test]
    fn the_right_and_bottom_edges_are_outside() {
        for (x, y) in [
            (300.0, 150.0), // right edge
            (200.0, 200.0), // bottom edge
            (99.0, 150.0),
            (200.0, 99.0),
        ] {
            assert_eq!(None, find(&[FRONT], Point::new(x, y)), "({x}, {y})");
        }
    }

    #[test]
    fn no_pin_under_the_point_finds_none() {
        assert_eq!(None, find(&[FRONT, BACK], Point::new(10.0, 10.0)));
        assert_eq!(None, find(&[], Point::new(10.0, 10.0)));
    }

    #[test]
    fn an_empty_rect_is_never_hit() {
        assert_eq!(
            None,
            find(
                &[Rect::EMPTY, Rect::new(10.0, 10.0, 0.0, 0.0)],
                Point::new(10.0, 10.0)
            )
        );
    }

    #[test]
    fn negative_coordinates_on_a_monitor_left_of_the_primary_work() {
        assert_eq!(
            Some(0),
            find(
                &[Rect::new(-1920.0, 0.0, 300.0, 300.0)],
                Point::new(-1800.0, 10.0)
            )
        );
    }
}
