//! Snipaste-style keyboard cursor control (C# `CursorNudge.cs`): W/A/S/D (and the arrows
//! while framing) move the OS cursor by one pixel, accelerating while the key auto-repeats.
//! Holding the left button at the same time gives pixel-exact dragging, since every drag
//! follows the cursor. The platform layer moves the cursor; the virtual desktop's bounds
//! come in as a parameter.

use crate::geom::PixelRect;
use crate::input::key::Key;

/// The largest step, in physical px, a held key reaches.
pub const MAX_STEP: i32 = 8;

/// The step for the `repeat_count`-th auto-repeat of the key (0 = the press itself):
/// 1, 1, 1, 2, 4, 8, 8 ... px.
pub fn step(repeat_count: i32) -> i32 {
    if repeat_count < 3 {
        return 1;
    }
    let doublings = repeat_count - 2;
    if doublings >= 3 {
        MAX_STEP
    } else {
        MAX_STEP.min(1 << doublings)
    }
}

/// The unit step a key stands for; (0, 0) for any other key.
pub fn direction(key: Key) -> (i32, i32) {
    match key {
        Key::W | Key::Up => (0, -1),
        Key::A | Key::Left => (-1, 0),
        Key::S | Key::Down => (0, 1),
        Key::D | Key::Right => (1, 0),
        _ => (0, 0),
    }
}

/// Keep a physical screen point on the virtual desktop's last pixel row and column; the
/// origin can be negative when a monitor sits left of or above the primary.
pub fn clamp(x: i32, y: i32, screen: PixelRect) -> (i32, i32) {
    let last = |origin: i32, side: i32| origin.saturating_add(side.max(1) - 1);
    (
        x.clamp(screen.x, last(screen.x, screen.width)),
        y.clamp(screen.y, last(screen.y, screen.height)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from CursorNudgeTests.cs.

    // ------------------------------------------------------------ step ---

    #[test]
    fn step_starts_at_one_pixel_then_accelerates() {
        for (repeat_count, expected) in [
            (0, 1), // the press itself
            (1, 1),
            (2, 1),
            (3, 2),
            (4, 4),
            (5, 8),
        ] {
            assert_eq!(step(repeat_count), expected, "{repeat_count}");
        }
    }

    #[test]
    fn step_is_capped_at_the_maximum() {
        for repeat_count in [6, 40, i32::MAX] {
            assert_eq!(step(repeat_count), MAX_STEP, "{repeat_count}");
        }
    }

    #[test]
    fn step_treats_a_negative_count_as_the_first_press() {
        assert_eq!(step(-1), 1);
    }

    // ------------------------------------------------------------ direction ---

    #[test]
    fn direction_maps_wasd_and_the_arrows_to_unit_steps() {
        for (key, dx, dy) in [
            (Key::W, 0, -1),
            (Key::Up, 0, -1),
            (Key::A, -1, 0),
            (Key::Left, -1, 0),
            (Key::S, 0, 1),
            (Key::Down, 0, 1),
            (Key::D, 1, 0),
            (Key::Right, 1, 0),
        ] {
            assert_eq!(direction(key), (dx, dy), "{key:?}");
        }
    }

    #[test]
    fn direction_is_zero_for_any_other_key() {
        for key in [Key::Q, Key::Space] {
            assert_eq!(direction(key), (0, 0), "{key:?}");
        }
    }

    // ------------------------------------------------------------ clamp ---

    #[test]
    fn clamp_leaves_an_on_screen_point_alone() {
        let screen = PixelRect::new(0, 0, 1920, 1080);

        assert_eq!(clamp(500, 400, screen), (500, 400));
    }

    #[test]
    fn clamp_stops_at_the_last_pixel_of_each_edge() {
        let screen = PixelRect::new(0, 0, 1920, 1080);
        for (x, y, ex, ey) in [
            (-1, 500, 0, 500),
            (1920, 500, 1919, 500),
            (500, -8, 500, 0),
            (500, 1080, 500, 1079),
        ] {
            assert_eq!(clamp(x, y, screen), (ex, ey), "({x}, {y})");
        }
    }

    #[test]
    fn clamp_handles_a_virtual_screen_with_a_negative_origin() {
        // A monitor left of and above the primary one: the desktop starts at (-1920, -300).
        let screen = PixelRect::new(-1920, -300, 3840, 1380);
        for (x, y, ex, ey) in [
            (-1921, 0, -1920, 0),
            (1920, 0, 1919, 0),
            (0, -301, 0, -300),
            (0, 1080, 0, 1079),
            (-100, -100, -100, -100),
        ] {
            assert_eq!(clamp(x, y, screen), (ex, ey), "({x}, {y})");
        }
    }
}
