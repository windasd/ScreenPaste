//! Geometry for the 8 resize handles, shared by the capture region, a magnifier's framed
//! source and a pin's border (which scales it, keeping its shape). Handle indices are
//! `0=NW 1=N 2=NE 3=W 4=E 5=SW 6=S 7=SE` (C# `HandleGeometry.cs`).
//!
//! Deliberately free of any UI type so the arithmetic can be unit tested without a
//! dispatcher — the edge maths used to live inline in two mouse handlers, where it was
//! unreachable by tests and had drifted into two copies of the same index convention.

use crate::geom::{Point, Rect};

pub const COUNT: usize = 8;

pub const NW: usize = 0;
pub const N: usize = 1;
pub const NE: usize = 2;
pub const W: usize = 3;
pub const E: usize = 4;
pub const SW: usize = 5;
pub const S: usize = 6;
pub const SE: usize = 7;

/// Which edges of the rect a handle drags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    pub west: bool,
    pub east: bool,
    pub north: bool,
    pub south: bool,
}

/// Which edges of the rect the given handle drags.
pub fn edges_for(index: usize) -> Edges {
    Edges {
        west: matches!(index, NW | W | SW),
        east: matches!(index, NE | E | SE),
        north: matches!(index, NW | N | NE),
        south: matches!(index, SW | S | SE),
    }
}

/// `start` after dragging handle `index` by (`dx`, `dy`): only the edges that handle owns
/// move, held inside `bounds` and never thinner than `min_size`.
///
/// The clamp limits go through [`clamp_tolerant`] because they CAN invert: `start` may
/// already lie outside `bounds` when the capture region was resized smaller underneath an
/// existing annotation. A clamp that rejected inverted limits previously took down the whole
/// capture session.
pub fn drag_edges(
    start: Rect,
    index: usize,
    dx: f64,
    dy: f64,
    min_size: f64,
    bounds: Rect,
) -> Rect {
    let edges = edges_for(index);

    let (mut left, mut top, mut right, mut bottom) =
        (start.x, start.y, start.right(), start.bottom());

    if edges.west {
        left = clamp_tolerant(left + dx, bounds.left(), right - min_size);
    }
    if edges.east {
        right = clamp_tolerant(right + dx, left + min_size, bounds.right());
    }
    if edges.north {
        top = clamp_tolerant(top + dy, bounds.top(), bottom - min_size);
    }
    if edges.south {
        bottom = clamp_tolerant(bottom + dy, top + min_size, bounds.bottom());
    }

    Rect::new(
        left,
        top,
        min_size.max(right - left),
        min_size.max(bottom - top),
    )
}

/// Ctrl+drag of a handle: resize about the centre. The edges handle `index` owns move by
/// the drag, and the opposite edges by the mirrored amount, so the centre stays put. Growth
/// stops when either edge of an axis reaches `bounds` and shrinking stops at `min_size`;
/// like [`drag_edges`], inverted limits collapse to the minimum instead of failing.
pub fn drag_edges_symmetric(
    start: Rect,
    index: usize,
    dx: f64,
    dy: f64,
    min_size: f64,
    bounds: Rect,
) -> Rect {
    let edges = edges_for(index);

    // Growth per side: dragging an east/south edge out is +delta, a west/north one -delta.
    let gx = if edges.west || edges.east {
        symmetric_growth(
            if edges.east { dx } else { -dx },
            start.width,
            start.left() - bounds.left(),
            bounds.right() - start.right(),
            min_size,
        )
    } else {
        0.0
    };
    let gy = if edges.north || edges.south {
        symmetric_growth(
            if edges.south { dy } else { -dy },
            start.height,
            start.top() - bounds.top(),
            bounds.bottom() - start.bottom(),
            min_size,
        )
    } else {
        0.0
    };

    Rect::new(
        start.x - gx,
        start.y - gy,
        min_size.max(start.width + 2.0 * gx),
        min_size.max(start.height + 2.0 * gy),
    )
}

/// One axis of [`drag_edges_symmetric`]: the growth applied to each side, at least what
/// keeps `min_size` and at most the room on the tighter side.
fn symmetric_growth(
    growth: f64,
    size: f64,
    room_before: f64,
    room_after: f64,
    min_size: f64,
) -> f64 {
    clamp_tolerant(growth, (min_size - size) / 2.0, room_before.min(room_after))
}

/// A pin's border drag: scale `start` keeping its width-to-height ratio. A corner handle
/// scales by whichever of its two edges moved further (relative to its side) and keeps the
/// opposite corner; an edge handle keeps the opposite edge and stays centred along it
/// ([`resize_anchored`]). The shorter side never drops below `min_size`; an empty rect is
/// left as it is. Unbounded: the caller clamps the result (a pin's zoom range).
pub fn drag_edges_aspect(start: Rect, index: usize, dx: f64, dy: f64, min_size: f64) -> Rect {
    if start.is_empty() || start.width <= 0.0 || start.height <= 0.0 {
        return start;
    }
    let edges = edges_for(index);

    // The scale each owned axis asks for: dragging an east/south edge out is +delta.
    let sx = (edges.west || edges.east)
        .then(|| (start.width + if edges.east { dx } else { -dx }) / start.width);
    let sy = (edges.north || edges.south)
        .then(|| (start.height + if edges.south { dy } else { -dy }) / start.height);
    let scale = match (sx, sy) {
        (Some(x), Some(y)) => {
            if (x - 1.0).abs() >= (y - 1.0).abs() {
                x
            } else {
                y
            }
        }
        (Some(x), None) => x,
        (None, Some(y)) => y,
        (None, None) => 1.0,
    };
    let scale = scale.max(min_size / start.width.min(start.height));
    resize_anchored(start, index, start.width * scale, start.height * scale)
}

/// `start` at a new size, kept where handle `index` does not drag: a corner handle keeps
/// the opposite corner, an edge handle the opposite edge with the rect centred along it.
pub fn resize_anchored(start: Rect, index: usize, width: f64, height: f64) -> Rect {
    let edges = edges_for(index);
    let x = if edges.west {
        start.right() - width
    } else if edges.east {
        start.left()
    } else {
        start.x + (start.width - width) / 2.0
    };
    let y = if edges.north {
        start.bottom() - height
    } else if edges.south {
        start.top()
    } else {
        start.y + (start.height - height) / 2.0
    };
    Rect::new(x, y, width, height)
}

/// The handle a pin's border offers at `p` (physical px, as GetWindowRect gives the rect:
/// the right and bottom edges outside): an edge within `band` px of it, a corner where the
/// point is near one edge and within twice the band of the other, so corners are easier to
/// catch. `None` inside or outside.
pub fn border_handle_at(r: Rect, p: Point, band: f64) -> Option<usize> {
    if r.is_empty() || band <= 0.0 {
        return None;
    }
    if p.x < r.left() || p.x >= r.right() || p.y < r.top() || p.y >= r.bottom() {
        return None;
    }

    // Distances in whole pixels from each edge's own pixel row or column.
    let dl = p.x - r.left();
    let dr = r.right() - 1.0 - p.x;
    let dt = p.y - r.top();
    let db = r.bottom() - 1.0 - p.y;
    let (w, e, n, s) = (dl < band, dr < band, dt < band, db < band);
    if !(w || e || n || s) {
        return None;
    }

    let reach = band * 2.0;
    if (w && dt < reach) || (n && dl < reach) {
        return Some(NW);
    }
    if (e && dt < reach) || (n && dr < reach) {
        return Some(NE);
    }
    if (w && db < reach) || (s && dl < reach) {
        return Some(SW);
    }
    if (e && db < reach) || (s && dr < reach) {
        return Some(SE);
    }
    if n {
        return Some(N);
    }
    if s {
        return Some(S);
    }
    Some(if w { W } else { E })
}

/// Move `r` back inside `bounds`, keeping its size; it is shrunk only when it is too large
/// to fit.
pub fn clamp_into(r: Rect, bounds: Rect, min_size: f64) -> Rect {
    let w = clamp(r.width, min_size, min_size.max(bounds.width));
    let h = clamp(r.height, min_size, min_size.max(bounds.height));
    Rect::new(
        clamp_tolerant(r.x, bounds.left(), bounds.right() - w),
        clamp_tolerant(r.y, bounds.top(), bounds.bottom() - h),
        w,
        h,
    )
}

/// Top-left positions for 8 handles of `handle_size` px around `r`. `outside` rings them
/// just outside the rect, leaving its interior free to grab — which matters for a small
/// rect, where straddling handles would cover it completely; otherwise they straddle its
/// border.
pub fn place(r: Rect, handle_size: f64, outside: bool) -> [Point; COUNT] {
    let half = handle_size / 2.0;
    let (x, y, w, h) = (r.x, r.y, r.width, r.height);

    // Straddling centres each handle on the edge; "outside" pushes it fully clear of it.
    let lead = if outside { handle_size } else { half };
    let trail = if outside { 0.0 } else { half };

    [
        Point::new(x - lead, y - lead),                // NW
        Point::new(x + w / 2.0 - half, y - lead),      // N
        Point::new(x + w - trail, y - lead),           // NE
        Point::new(x - lead, y + h / 2.0 - half),      // W
        Point::new(x + w - trail, y + h / 2.0 - half), // E
        Point::new(x - lead, y + h - trail),           // SW
        Point::new(x + w / 2.0 - half, y + h - trail), // S
        Point::new(x + w - trail, y + h - trail),      // SE
    ]
}

/// C# `Math.Clamp` without its exception on inverted limits (or Rust's panic): `min` when
/// `value` is below it, else `max` when above that, else `value` (NaN passes through).
pub(crate) fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Clamp that yields `min` on inverted limits instead of failing, so an out-of-bounds rect
/// collapses to its minimum rather than crashing.
pub(crate) fn clamp_tolerant(value: f64, min: f64, max: f64) -> f64 {
    if max < min {
        min
    } else {
        clamp(value, min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from HandleGeometryTests.cs.

    const BOUNDS: Rect = Rect::new(0.0, 0.0, 1000.0, 800.0);
    const MIN: f64 = 6.0;
    const PIN: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);

    fn all_handles() -> std::ops::Range<usize> {
        0..COUNT
    }

    fn assert_close(actual: f64, expected: f64, digits: i32) {
        let tolerance = 0.5 * 10f64.powi(-digits);
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} != {expected}"
        );
    }

    // ------------------------------------------------------------ regression ---

    /// Regression: a magnifier's framed source is stored in region-local coords, so
    /// shrinking the capture region can leave it outside the region. The clamp limits then
    /// invert, and a strict clamp threw — which closed the overlay, discarding every
    /// annotation in the session.
    #[test]
    fn drag_edges_does_not_fail_when_start_lies_outside_shrunken_bounds() {
        for handle in all_handles() {
            // Arrange: region shrank to 500x50; the framed source is still out at x=900,y=100.
            let shrunk = Rect::new(0.0, 0.0, 500.0, 50.0);
            let stranded = Rect::new(900.0, 100.0, 60.0, 60.0);

            // Act
            let result = drag_edges(stranded, handle, 5.0, 5.0, MIN, shrunk);

            // Assert: it degrades to a minimum-size rect instead of failing.
            assert!(result.width >= MIN, "handle {handle}");
            assert!(result.height >= MIN, "handle {handle}");
        }
    }

    // ------------------------------------------------------------ edge ownership ---

    #[test]
    fn edges_for_maps_index_to_compass_edges() {
        let rows = [
            (0, true, false, true, false),  // NW
            (1, false, false, true, false), // N
            (2, false, true, true, false),  // NE
            (3, true, false, false, false), // W
            (4, false, true, false, false), // E
            (5, true, false, false, true),  // SW
            (6, false, false, false, true), // S
            (7, false, true, false, true),  // SE
        ];
        for (index, west, east, north, south) in rows {
            assert_eq!(
                edges_for(index),
                Edges {
                    west,
                    east,
                    north,
                    south
                },
                "handle {index}"
            );
        }
    }

    #[test]
    fn drag_edges_moves_only_the_edges_the_handle_owns() {
        let start = Rect::new(100.0, 100.0, 200.0, 150.0);

        // East handle: right edge moves, the other three stay put.
        let east = drag_edges(start, E, 40.0, 999.0, MIN, BOUNDS);

        assert_eq!(east.x, start.x);
        assert_eq!(east.y, start.y);
        assert_eq!(east.bottom(), start.bottom());
        assert_eq!(east.right(), start.right() + 40.0);
    }

    #[test]
    fn drag_edges_moves_leading_edges_for_north_west_handle() {
        let start = Rect::new(100.0, 100.0, 200.0, 150.0);

        let nw = drag_edges(start, NW, 20.0, 10.0, MIN, BOUNDS);

        assert_eq!(nw.x, 120.0);
        assert_eq!(nw.y, 110.0);
        assert_eq!(nw.right(), start.right()); // opposite edges pinned
        assert_eq!(nw.bottom(), start.bottom());
    }

    // ------------------------------------------------------------ clamping ---

    #[test]
    fn drag_edges_holds_the_rect_inside_bounds() {
        let start = Rect::new(100.0, 100.0, 200.0, 150.0);

        let result = drag_edges(start, SE, 9999.0, 9999.0, MIN, BOUNDS);

        assert_eq!(result.right(), BOUNDS.right());
        assert_eq!(result.bottom(), BOUNDS.bottom());
    }

    #[test]
    fn drag_edges_stops_at_minimum_size_when_dragged_past_the_opposite_edge() {
        let start = Rect::new(100.0, 100.0, 200.0, 150.0);

        let result = drag_edges(start, NW, 9999.0, 9999.0, MIN, BOUNDS);

        assert_eq!(result.width, MIN);
        assert_eq!(result.height, MIN);
    }

    // ------------------------------------------------------------ symmetric (Ctrl) ---

    #[test]
    fn drag_edges_symmetric_keeps_the_centre_fixed() {
        for handle in all_handles() {
            let start = Rect::new(300.0, 200.0, 200.0, 150.0);

            let result = drag_edges_symmetric(start, handle, 30.0, -20.0, MIN, BOUNDS);

            assert_eq!(result.center(), start.center(), "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_symmetric_moves_the_opposite_edge_by_the_mirrored_delta() {
        let rows = [
            (4, 30.0, 0.0, 270.0, 200.0, 260.0, 150.0), // E dragged out: W follows the other way
            (3, 30.0, 0.0, 330.0, 200.0, 140.0, 150.0), // W dragged in: E follows inward
            (1, 0.0, -20.0, 300.0, 180.0, 200.0, 190.0), // N dragged up: S goes down
            (6, 0.0, -20.0, 300.0, 220.0, 200.0, 110.0), // S dragged up: N comes down
            (7, 10.0, 10.0, 290.0, 190.0, 220.0, 170.0), // SE: both axes
            (0, 10.0, 10.0, 310.0, 210.0, 180.0, 130.0), // NW dragged inward
        ];
        for (handle, dx, dy, x, y, w, h) in rows {
            let start = Rect::new(300.0, 200.0, 200.0, 150.0);

            let result = drag_edges_symmetric(start, handle, dx, dy, MIN, BOUNDS);

            assert_eq!(result, Rect::new(x, y, w, h), "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_symmetric_leaves_the_axes_a_handle_does_not_own() {
        for handle in [N, S] {
            let start = Rect::new(300.0, 200.0, 200.0, 150.0);

            let result = drag_edges_symmetric(start, handle, 999.0, 10.0, MIN, BOUNDS);

            assert_eq!(result.x, start.x, "handle {handle}");
            assert_eq!(result.width, start.width, "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_symmetric_cannot_grow_a_rect_filling_the_bounds() {
        let rows = [
            (0, -50.0, -50.0),
            (1, 0.0, -50.0),
            (2, 50.0, -50.0),
            (3, -50.0, 0.0),
            (4, 50.0, 0.0),
            (5, -50.0, 50.0),
            (6, 0.0, 50.0),
            (7, 50.0, 50.0),
        ];
        for (handle, dx, dy) in rows {
            // Every handle dragged outward: the mirrored edge already sits on the bounds too.
            let result = drag_edges_symmetric(BOUNDS, handle, dx, dy, MIN, BOUNDS);

            assert_eq!(result, BOUNDS, "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_symmetric_stops_both_edges_when_the_nearer_one_reaches_the_bounds() {
        // 100 px of room on the left, 700 on the right: the growth stops at 100 per side.
        let start = Rect::new(100.0, 100.0, 200.0, 150.0);

        let result = drag_edges_symmetric(start, E, 500.0, 0.0, MIN, BOUNDS);

        assert_eq!(result, Rect::new(0.0, 100.0, 400.0, 150.0));
    }

    #[test]
    fn drag_edges_symmetric_stops_at_minimum_size_around_the_centre() {
        for handle in all_handles() {
            let start = Rect::new(300.0, 200.0, 200.0, 150.0);
            let edges = edges_for(handle);
            // Drag every handle far inward, past the centre.
            let dx = if edges.west { 9999.0 } else { -9999.0 };
            let dy = if edges.north { 9999.0 } else { -9999.0 };

            let result = drag_edges_symmetric(start, handle, dx, dy, MIN, BOUNDS);

            let width = if edges.west || edges.east {
                MIN
            } else {
                start.width
            };
            let height = if edges.north || edges.south {
                MIN
            } else {
                start.height
            };
            assert_eq!(result.width, width, "handle {handle}");
            assert_eq!(result.height, height, "handle {handle}");
            assert_eq!(result.center(), Point::new(400.0, 275.0), "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_symmetric_does_not_fail_when_start_lies_outside_shrunken_bounds() {
        for handle in all_handles() {
            let shrunk = Rect::new(0.0, 0.0, 500.0, 50.0);
            let stranded = Rect::new(900.0, 100.0, 60.0, 60.0);

            let result = drag_edges_symmetric(stranded, handle, 5.0, 5.0, MIN, shrunk);

            assert!(result.width >= MIN, "handle {handle}");
            assert!(result.height >= MIN, "handle {handle}");
        }
    }

    #[test]
    fn clamp_into_pulls_a_stranded_rect_back_inside_keeping_its_size() {
        let stranded = Rect::new(900.0, 100.0, 60.0, 60.0);

        let result = clamp_into(stranded, Rect::new(0.0, 0.0, 500.0, 400.0), MIN);

        assert_eq!(result, Rect::new(440.0, 100.0, 60.0, 60.0));
    }

    #[test]
    fn clamp_into_shrinks_a_rect_too_large_for_the_bounds() {
        let huge = Rect::new(0.0, 0.0, 900.0, 900.0);

        let result = clamp_into(huge, Rect::new(0.0, 0.0, 500.0, 400.0), MIN);

        assert_eq!(result, Rect::new(0.0, 0.0, 500.0, 400.0));
    }

    // ------------------------------------------------------------ aspect (pin border) ---

    #[test]
    fn drag_edges_aspect_scales_from_the_opposite_edge_or_corner() {
        let rows = [
            (7, 50.0, 10.0, 100.0, 100.0, 250.0, 125.0), // SE: the wider move sets the scale
            (7, 10.0, 50.0, 100.0, 100.0, 300.0, 150.0), // SE: the taller move does
            (0, 20.0, 0.0, 120.0, 110.0, 180.0, 90.0),   // NW dragged in: the SE corner stays
            (2, 20.0, -30.0, 100.0, 70.0, 260.0, 130.0), // NE out: the SW corner stays
            (4, 100.0, 0.0, 100.0, 75.0, 300.0, 150.0),  // E: the W edge stays, centred vertically
            (3, -50.0, 0.0, 50.0, 87.5, 250.0, 125.0),   // W: the E edge stays
            (1, 0.0, -50.0, 50.0, 50.0, 300.0, 150.0),   // N: the S edge stays, centred across
            (6, 0.0, 20.0, 80.0, 100.0, 240.0, 120.0),   // S: the N edge stays
        ];
        for (handle, dx, dy, x, y, w, h) in rows {
            let result = drag_edges_aspect(PIN, handle, dx, dy, MIN);

            assert_eq!(
                result,
                Rect::new(x, y, w, h),
                "handle {handle} ({dx}, {dy})"
            );
        }
    }

    #[test]
    fn drag_edges_aspect_keeps_the_ratio() {
        for handle in all_handles() {
            let result = drag_edges_aspect(PIN, handle, 37.0, -23.0, MIN);

            assert_close(result.width / result.height, 2.0, 9);
        }
    }

    #[test]
    fn drag_edges_aspect_stops_at_the_minimum_size_keeping_the_ratio() {
        for handle in all_handles() {
            let edges = edges_for(handle);
            let dx = if edges.west { 9999.0 } else { -9999.0 };
            let dy = if edges.north { 9999.0 } else { -9999.0 };

            let result = drag_edges_aspect(PIN, handle, dx, dy, MIN);

            assert_eq!(result.height, MIN, "handle {handle}");
            assert_eq!(result.width, 2.0 * MIN, "handle {handle}");
        }
    }

    #[test]
    fn drag_edges_aspect_of_an_empty_rect_leaves_it() {
        let flat = Rect::new(10.0, 10.0, 0.0, 50.0);

        assert_eq!(drag_edges_aspect(flat, SE, 20.0, 20.0, MIN), flat);
    }

    #[test]
    fn resize_anchored_keeps_what_the_handle_does_not_drag() {
        let rows = [
            (0, 150.0, 150.0, 150.0, 50.0), // NW: the SE corner stays
            (7, 100.0, 100.0, 150.0, 50.0), // SE: the NW corner stays
            (4, 100.0, 125.0, 150.0, 50.0), // E: the W edge stays, centred vertically
            (1, 125.0, 150.0, 150.0, 50.0), // N: the S edge stays, centred across
        ];
        for (handle, x, y, w, h) in rows {
            let result = resize_anchored(PIN, handle, 150.0, 50.0);

            assert_eq!(result, Rect::new(x, y, w, h), "handle {handle}");
        }
    }

    // ------------------------------------------------------------ border band (pin) ---

    #[test]
    fn border_handle_at_finds_the_edge_or_corner_under_the_point() {
        let rows = [
            (101.0, 101.0, 0), // NW
            (200.0, 101.0, 1), // N
            (298.0, 101.0, 2), // NE
            (101.0, 150.0, 3), // W
            (299.0, 150.0, 4), // E
            (101.0, 199.0, 5), // SW
            (200.0, 199.0, 6), // S
            (299.0, 199.0, 7), // SE
        ];
        for (x, y, expected) in rows {
            assert_eq!(
                border_handle_at(PIN, Point::new(x, y), 6.0),
                Some(expected),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn border_handle_at_corners_reach_along_the_edges() {
        let rows = [
            (110.0, 101.0, 0), // on the top edge, close to the corner
            (101.0, 110.0, 0), // on the left edge, close to the corner
            (113.0, 101.0, 1), // further along: the top edge
            (289.0, 199.0, 7),
        ];
        for (x, y, expected) in rows {
            assert_eq!(
                border_handle_at(PIN, Point::new(x, y), 6.0),
                Some(expected),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn border_handle_at_is_none_away_from_the_border() {
        let rows = [
            (200.0, 150.0), // the middle
            (99.0, 150.0),  // left of the rect
            (300.0, 150.0), // the right edge itself is outside, as GetWindowRect has it
            (200.0, 200.0),
        ];
        for (x, y) in rows {
            assert_eq!(
                border_handle_at(PIN, Point::new(x, y), 6.0),
                None,
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn border_handle_at_without_a_band_is_none() {
        assert_eq!(border_handle_at(PIN, Point::new(101.0, 101.0), 0.0), None);
    }

    // ------------------------------------------------------------ placement ---

    /// Regression: handles centred on the border cover a small framed area completely,
    /// leaving nothing to grab for moving it. Ringing the rect from outside keeps its
    /// interior free.
    #[test]
    fn place_outside_leaves_the_rect_interior_completely_free() {
        let small = Rect::new(200.0, 200.0, 20.0, 14.0);
        let handle_size = 12.0;

        let at = place(small, handle_size, true);

        let covered: f64 = at
            .iter()
            .map(|p| Rect::new(p.x, p.y, handle_size, handle_size).intersect(&small))
            .filter(|r| !r.is_empty())
            .map(|r| r.width * r.height)
            .sum();
        assert_eq!(covered, 0.0);
    }

    #[test]
    fn place_straddling_centres_each_handle_on_its_anchor() {
        let r = Rect::new(100.0, 100.0, 200.0, 150.0);
        let handle_size = 12.0;

        let at = place(r, handle_size, false);

        // NW handle straddles the top-left corner.
        assert_eq!(at[NW].x, r.x - handle_size / 2.0);
        assert_eq!(at[NW].y, r.y - handle_size / 2.0);
        // SE handle straddles the bottom-right corner.
        assert_eq!(at[SE].x, r.right() - handle_size / 2.0);
        assert_eq!(at[SE].y, r.bottom() - handle_size / 2.0);
    }

    #[test]
    fn place_returns_one_position_per_handle() {
        let at = place(Rect::new(0.0, 0.0, 50.0, 50.0), 12.0, true);

        assert_eq!(at.len(), COUNT);
    }
}
