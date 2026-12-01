//! Shift+drag: a move restricted to one axis, the one the pointer has travelled further
//! along (horizontal on a tie). Used for the capture region; annotations can share it
//! (C# `AxisLock.cs`).

/// (`dx`, `dy`) with the shorter axis zeroed.
pub fn apply(dx: f64, dy: f64) -> (f64, f64) {
    if dx.abs() >= dy.abs() {
        (dx, 0.0)
    } else {
        (0.0, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from AxisLockTests.cs.

    #[test]
    fn apply_keeps_the_horizontal_move_when_it_is_longer() {
        for (dx, dy, ex, ey) in [
            (30.0, 10.0, 30.0, 0.0),
            (-30.0, 10.0, -30.0, 0.0),
            (30.0, -29.5, 30.0, 0.0),
        ] {
            assert_eq!(apply(dx, dy), (ex, ey), "({dx}, {dy})");
        }
    }

    #[test]
    fn apply_keeps_the_vertical_move_when_it_is_longer() {
        for (dx, dy, ex, ey) in [
            (10.0, 30.0, 0.0, 30.0),
            (10.0, -30.0, 0.0, -30.0),
            (-0.5, 1.0, 0.0, 1.0),
        ] {
            assert_eq!(apply(dx, dy), (ex, ey), "({dx}, {dy})");
        }
    }

    #[test]
    fn apply_prefers_the_horizontal_move_on_a_tie() {
        for (dx, dy) in [(5.0, 5.0), (-5.0, 5.0), (5.0, -5.0)] {
            assert_eq!(apply(dx, dy), (dx, 0.0), "({dx}, {dy})");
        }
    }

    #[test]
    fn apply_with_no_movement_stays_put() {
        assert_eq!(apply(0.0, 0.0), (0.0, 0.0));
    }
}
