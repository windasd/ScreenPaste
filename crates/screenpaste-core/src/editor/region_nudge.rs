//! Snipaste's arrow keys once the capture region is chosen, a pixel per press (C#
//! `RegionNudge.cs`): plain arrows move the region, Ctrl+arrows grow the side the arrow
//! points to, and Shift+arrows move the opposite side in the arrow's direction (shrinking
//! it). Kept on the screenshot and never below the minimum size; resizing goes through
//! [`handle_geometry::drag_edges`], so it shares the handles' tolerance for inverted limits.

use crate::editor::handle_geometry::{self, E, N, S, W};
use crate::geom::Rect;
use crate::input::key::{Key, ModifierKeys};

/// One press, in physical px.
pub const STEP: f64 = 1.0;

/// `rect` after `key`; unchanged for any key other than an arrow, or an arrow held with
/// other modifiers.
pub fn apply(rect: Rect, key: Key, modifiers: ModifierKeys, bounds: Rect, min_size: f64) -> Rect {
    let Some((dx, dy)) = direction(key) else {
        return rect;
    };
    let (dx, dy) = (dx * STEP, dy * STEP);

    if modifiers == ModifierKeys::NONE {
        handle_geometry::clamp_into(rect.offset(dx, dy), bounds, min_size)
    } else if modifiers == ModifierKeys::CONTROL {
        handle_geometry::drag_edges(rect, grow_handle(key), dx, dy, min_size, bounds)
    } else if modifiers == ModifierKeys::SHIFT {
        handle_geometry::drag_edges(rect, shrink_handle(key), dx, dy, min_size, bounds)
    } else {
        rect
    }
}

/// The unit step an arrow stands for; `None` for any other key.
fn direction(key: Key) -> Option<(f64, f64)> {
    match key {
        Key::Up => Some((0.0, -1.0)),
        Key::Down => Some((0.0, 1.0)),
        Key::Left => Some((-1.0, 0.0)),
        Key::Right => Some((1.0, 0.0)),
        _ => None,
    }
}

/// Growing drags the edge the arrow points at outward.
fn grow_handle(key: Key) -> usize {
    match key {
        Key::Up => N,
        Key::Down => S,
        Key::Left => W,
        _ => E,
    }
}

/// Shrinking drags the opposite edge inward, in the arrow's direction.
fn shrink_handle(key: Key) -> usize {
    match key {
        Key::Up => S,
        Key::Down => N,
        Key::Left => E,
        _ => W,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from RegionNudgeTests.cs.

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;

    const BOUNDS: Rect = Rect::new(0.0, 0.0, 1000.0, 800.0);
    const START: Rect = Rect::new(100.0, 100.0, 200.0, 150.0);
    const MIN: f64 = 20.0;
    const ARROWS: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];

    // ------------------------------------------------------------ move ---

    #[test]
    fn plain_arrows_move_the_region_one_pixel_keeping_its_size() {
        for (key, x, y) in [
            (Key::Up, 100.0, 99.0),
            (Key::Down, 100.0, 101.0),
            (Key::Left, 99.0, 100.0),
            (Key::Right, 101.0, 100.0),
        ] {
            let r = apply(START, key, NONE, BOUNDS, MIN);

            assert_eq!(r, Rect::new(x, y, START.width, START.height), "{key:?}");
        }
    }

    #[test]
    fn plain_arrows_stop_at_the_screen_edge() {
        for key in ARROWS {
            // The region covers the whole screenshot: there is nowhere to move it.
            assert_eq!(apply(BOUNDS, key, NONE, BOUNDS, MIN), BOUNDS, "{key:?}");
        }
    }

    #[test]
    fn plain_arrows_keep_a_region_at_the_top_left_corner_in_place() {
        let corner = Rect::new(0.0, 0.0, 200.0, 150.0);

        assert_eq!(apply(corner, Key::Left, NONE, BOUNDS, MIN), corner);
        assert_eq!(apply(corner, Key::Up, NONE, BOUNDS, MIN), corner);
    }

    // ------------------------------------------------------------ grow ---

    #[test]
    fn ctrl_arrows_grow_the_side_the_arrow_points_to() {
        for (key, x, y, w, h) in [
            (Key::Up, 100.0, 99.0, 200.0, 151.0),     // the N edge moves up
            (Key::Down, 100.0, 100.0, 200.0, 151.0),  // the S edge moves down
            (Key::Left, 99.0, 100.0, 201.0, 150.0),   // the W edge moves left
            (Key::Right, 100.0, 100.0, 201.0, 150.0), // the E edge moves right
        ] {
            assert_eq!(
                apply(START, key, CTRL, BOUNDS, MIN),
                Rect::new(x, y, w, h),
                "{key:?}"
            );
        }
    }

    #[test]
    fn ctrl_arrows_cannot_grow_past_the_screen_edge() {
        for key in ARROWS {
            assert_eq!(apply(BOUNDS, key, CTRL, BOUNDS, MIN), BOUNDS, "{key:?}");
        }
    }

    // ------------------------------------------------------------ shrink ---

    #[test]
    fn shift_arrows_move_the_opposite_edge_in_the_arrows_direction() {
        for (key, x, y, w, h) in [
            (Key::Up, 100.0, 100.0, 200.0, 149.0),    // the S edge moves up
            (Key::Down, 100.0, 101.0, 200.0, 149.0),  // the N edge moves down
            (Key::Left, 100.0, 100.0, 199.0, 150.0),  // the E edge moves left
            (Key::Right, 101.0, 100.0, 199.0, 150.0), // the W edge moves right
        ] {
            assert_eq!(
                apply(START, key, SHIFT, BOUNDS, MIN),
                Rect::new(x, y, w, h),
                "{key:?}"
            );
        }
    }

    #[test]
    fn shift_arrows_never_shrink_below_the_minimum_size() {
        for key in ARROWS {
            let tiny = Rect::new(100.0, 100.0, MIN, MIN);

            assert_eq!(apply(tiny, key, SHIFT, BOUNDS, MIN), tiny, "{key:?}");
        }
    }

    // ------------------------------------------------------------ inverted limits ---

    #[test]
    fn apply_does_not_fail_when_the_region_lies_outside_the_bounds() {
        for (key, modifiers) in [
            (Key::Up, NONE),
            (Key::Left, CTRL),
            (Key::Right, SHIFT),
            (Key::Down, CTRL),
        ] {
            // Arrange: limits invert for a rect stranded beyond the right/bottom edges.
            let stranded = Rect::new(1200.0, 900.0, 60.0, 60.0);

            // Act
            let r = apply(stranded, key, modifiers, BOUNDS, MIN);

            // Assert: it degrades to a valid rect instead of failing.
            assert!(r.width >= MIN, "{key:?} {modifiers:?}");
            assert!(r.height >= MIN, "{key:?} {modifiers:?}");
        }
    }

    // ------------------------------------------------------------ other keys ---

    #[test]
    fn other_keys_and_modifiers_leave_the_region_alone() {
        for (key, modifiers) in [
            (Key::W, NONE),
            (Key::Enter, CTRL),
            (Key::Up, ModifierKeys::ALT),
            (Key::Left, ModifierKeys::CONTROL | ModifierKeys::SHIFT),
            (Key::Right, ModifierKeys::WINDOWS),
        ] {
            assert_eq!(
                apply(START, key, modifiers, BOUNDS, MIN),
                START,
                "{key:?} {modifiers:?}"
            );
        }
    }
}
