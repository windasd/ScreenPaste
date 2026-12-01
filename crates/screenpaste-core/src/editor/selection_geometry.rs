//! Selection-phase geometry for the capture overlay, in overlay-local physical px: the
//! Shift+drag square, the Space-held anchor move and the Ctrl+A screen cycle (C#
//! `SelectionGeometry.cs`). Free of any UI type, like
//! [`crate::editor::handle_geometry`], so it is unit tested without a window.

use crate::editor::handle_geometry::clamp_tolerant;
use crate::geom::{Point, Rect, Vector};

/// The square a Shift+drag from `start` to `p` frames: the longer of the two drag distances
/// on both axes, growing in the drag's direction and shrunk where needed so it stays inside
/// `bounds`.
pub fn square(start: Point, p: Point, bounds: Rect) -> Rect {
    let (dx, dy) = (p.x - start.x, p.y - start.y);
    let (right, down) = (dx >= 0.0, dy >= 0.0);

    let room_x = if right {
        bounds.right() - start.x
    } else {
        start.x - bounds.left()
    };
    let room_y = if down {
        bounds.bottom() - start.y
    } else {
        start.y - bounds.top()
    };
    let side = dx.abs().max(dy.abs()).min(room_x.min(room_y)).max(0.0);

    Rect::new(
        if right { start.x } else { start.x - side },
        if down { start.y } else { start.y - side },
        side,
        side,
    )
}

/// A drag anchor shifted by `delta` (Space held: the whole area travels with the pointer),
/// kept on the screenshot.
pub fn translate(start: Point, delta: Vector, bounds: Rect) -> Point {
    Point::new(
        clamp_tolerant(start.x + delta.x, bounds.left(), bounds.right()),
        clamp_tolerant(start.y + delta.y, bounds.top(), bounds.bottom()),
    )
}

/// Ctrl+A: anything else goes to the cursor's monitor, the monitor grows to all screens
/// (when there is more than one), and all screens go back to the monitor.
pub fn next_screen_rect(
    current: Option<Rect>,
    cursor_monitor: Rect,
    virtual_rect: Rect,
    monitor_count: usize,
) -> Rect {
    if monitor_count > 1 && current == Some(cursor_monitor) {
        virtual_rect
    } else {
        cursor_monitor
    }
}

/// The monitor containing `p` (a shared edge belongs to the monitor that starts there),
/// else the nearest one, else `fallback`.
pub fn monitor_at(monitors: &[Rect], p: Point, fallback: Rect) -> Rect {
    let mut nearest = None;
    let mut best = f64::MAX;
    for m in monitors {
        if p.x >= m.left() && p.x < m.right() && p.y >= m.top() && p.y < m.bottom() {
            return *m;
        }

        let dx = (m.left() - p.x).max(p.x - m.right()).max(0.0);
        let dy = (m.top() - p.y).max(p.y - m.bottom()).max(0.0);
        let distance = dx * dx + dy * dy;
        if distance < best {
            best = distance;
            nearest = Some(*m);
        }
    }
    nearest.unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from SelectionGeometryTests.cs.

    const BOUNDS: Rect = Rect::new(0.0, 0.0, 1000.0, 800.0);

    // Two side-by-side 1920x1080 monitors; the virtual screen is their bounding box.
    const LEFT: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    const RIGHT: Rect = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
    const VIRTUAL: Rect = Rect::new(0.0, 0.0, 3840.0, 1080.0);

    // ------------------------------------------------------------ square ---

    #[test]
    fn square_takes_the_longer_side_in_the_drag_direction() {
        for (px, py, x, y, side) in [
            (600.0, 450.0, 500.0, 400.0, 100.0), // down-right, dx dominant
            (550.0, 500.0, 500.0, 400.0, 100.0), // down-right, dy dominant
            (400.0, 450.0, 400.0, 400.0, 100.0), // down-left
            (600.0, 350.0, 500.0, 300.0, 100.0), // up-right
            (420.0, 300.0, 400.0, 300.0, 100.0), // up-left, dy dominant
        ] {
            let start = Point::new(500.0, 400.0);

            let r = square(start, Point::new(px, py), BOUNDS);

            assert_eq!(r, Rect::new(x, y, side, side), "({px}, {py})");
        }
    }

    #[test]
    fn square_stops_at_the_nearer_screen_edge_and_stays_square() {
        // 50 px of room to the right, plenty below: the square cannot outgrow 50.
        let start = Point::new(950.0, 100.0);

        let r = square(start, Point::new(980.0, 400.0), BOUNDS);

        assert_eq!(r, Rect::new(950.0, 100.0, 50.0, 50.0));
    }

    #[test]
    fn square_stops_at_the_top_left_edges_for_an_up_left_drag() {
        let start = Point::new(30.0, 300.0);

        let r = square(start, Point::new(0.0, 0.0), BOUNDS);

        assert_eq!(r, Rect::new(0.0, 270.0, 30.0, 30.0));
    }

    #[test]
    fn square_with_no_movement_is_empty_at_the_start() {
        let r = square(Point::new(200.0, 200.0), Point::new(200.0, 200.0), BOUNDS);

        assert_eq!(r, Rect::new(200.0, 200.0, 0.0, 0.0));
    }

    #[test]
    fn square_never_goes_negative_when_the_start_lies_outside_the_bounds() {
        let r = square(Point::new(1200.0, 100.0), Point::new(1300.0, 200.0), BOUNDS);

        assert_eq!(r.width, 0.0);
        assert_eq!(r.height, 0.0);
    }

    // ------------------------------------------------------------ translate ---

    #[test]
    fn translate_moves_the_anchor_by_the_delta() {
        let moved = translate(Point::new(100.0, 200.0), Vector::new(15.0, -20.0), BOUNDS);

        assert_eq!(moved, Point::new(115.0, 180.0));
    }

    #[test]
    fn translate_keeps_the_anchor_on_the_screenshot() {
        for (dx, dy, x, y) in [
            (-500.0, 0.0, 0.0, 200.0),
            (5000.0, 0.0, 1000.0, 200.0),
            (0.0, -900.0, 100.0, 0.0),
            (0.0, 900.0, 100.0, 800.0),
        ] {
            let moved = translate(Point::new(100.0, 200.0), Vector::new(dx, dy), BOUNDS);

            assert_eq!(moved, Point::new(x, y), "({dx}, {dy})");
        }
    }

    // ------------------------------------------------------------ next_screen_rect ---

    #[test]
    fn next_screen_rect_from_nothing_picks_the_cursors_monitor() {
        assert_eq!(next_screen_rect(None, RIGHT, VIRTUAL, 2), RIGHT);
    }

    #[test]
    fn next_screen_rect_from_an_arbitrary_area_picks_the_cursors_monitor() {
        let area = Rect::new(10.0, 10.0, 300.0, 200.0);

        assert_eq!(next_screen_rect(Some(area), LEFT, VIRTUAL, 2), LEFT);
    }

    #[test]
    fn next_screen_rect_from_the_monitor_grows_to_all_screens() {
        assert_eq!(next_screen_rect(Some(LEFT), LEFT, VIRTUAL, 2), VIRTUAL);
    }

    #[test]
    fn next_screen_rect_from_all_screens_goes_back_to_the_monitor() {
        assert_eq!(next_screen_rect(Some(VIRTUAL), LEFT, VIRTUAL, 2), LEFT);
    }

    #[test]
    fn next_screen_rect_with_one_monitor_stays_on_it() {
        let only = Rect::new(0.0, 0.0, 1920.0, 1080.0);

        assert_eq!(next_screen_rect(None, only, only, 1), only);
        assert_eq!(next_screen_rect(Some(only), only, only, 1), only);
    }

    // ------------------------------------------------------------ monitor_at ---

    #[test]
    fn monitor_at_finds_the_monitor_under_the_point() {
        let monitors = [LEFT, RIGHT];
        for (x, y, expected) in [
            (100.0, 100.0, 0),
            (1919.0, 500.0, 0),
            (1920.0, 500.0, 1), // a shared edge belongs to the monitor that starts there
            (3000.0, 1079.0, 1),
        ] {
            assert_eq!(
                monitor_at(&monitors, Point::new(x, y), VIRTUAL),
                monitors[expected],
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn monitor_at_in_a_dead_zone_falls_back_to_the_nearest_monitor() {
        // A 1280x720 monitor right of a 1920x1080 one leaves a gap below it.
        let small = Rect::new(1920.0, 0.0, 1280.0, 720.0);
        let monitors = [LEFT, small];

        assert_eq!(
            monitor_at(&monitors, Point::new(2500.0, 1000.0), VIRTUAL),
            small
        );
    }

    #[test]
    fn monitor_at_with_no_monitors_returns_the_fallback() {
        assert_eq!(monitor_at(&[], Point::new(5.0, 5.0), VIRTUAL), VIRTUAL);
    }
}
