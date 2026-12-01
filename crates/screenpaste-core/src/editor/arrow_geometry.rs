//! Geometry for the line/arrow annotation tool, shared by the capture and recording
//! editors (C# `ArrowGeometry.cs`). Where WPF returned a `GeometryGroup`, this returns an
//! [`ArrowShape`]: stroke its `line` (round caps) and fill its `heads`, both in the line
//! colour — the stroke draws the segments, the fill closes the arrowhead triangles.

use std::f64::consts::PI;

use crate::editor::color_format::round_half_even;
use crate::geom::{Point, Rect, Vector};

/// A filled arrowhead: its tip, then the two corners of its base.
pub type Triangle = [Point; 3];

/// What a line or line strip draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArrowShape {
    /// The open polyline to stroke (never filled), shortened under each arrowhead so a
    /// round line cap never pokes past the tip. Empty when there is nothing to draw.
    pub line: Vec<Point>,
    /// The filled arrowheads: the start's (if any) before the end's.
    pub heads: Vec<Triangle>,
}

impl ArrowShape {
    /// The bounds of the line and the arrowheads, without the pen's width (WPF
    /// `Geometry.Bounds`); [`Rect::EMPTY`] when there is nothing.
    pub fn bounds(&self) -> Rect {
        self.line
            .iter()
            .chain(self.heads.iter().flatten())
            .fold(Rect::EMPTY, |r, p| r.union_point(*p))
    }

    /// The number of separately drawn parts: the line, then each arrowhead (the children
    /// of the C# `GeometryGroup`).
    pub fn part_count(&self) -> usize {
        usize::from(!self.line.is_empty()) + self.heads.len()
    }

    /// Whether `p` lies in a filled part: only the arrowheads, never the area the open line
    /// strip would close around.
    pub fn fill_contains(&self, p: Point) -> bool {
        self.heads.iter().any(|t| triangle_contains(t, p))
    }
}

/// Line with optional filled arrowheads; the stroked segment is shortened under each head
/// so a round line cap never pokes past the tip.
pub fn build(a: Point, b: Point, width: f64, arrow_start: bool, arrow_end: bool) -> ArrowShape {
    let d = b - a;
    let len = d.length();
    if len < 0.01 {
        return ArrowShape {
            line: vec![a, b],
            heads: Vec::new(),
        };
    }
    let d = d / len;
    let perp = Vector::new(-d.y, d.x);
    let head = head_length(width, len);
    let half_w = head * 0.45;

    let line_a = if arrow_start { a + d * (head * 0.8) } else { a };
    let line_b = if arrow_end { b - d * (head * 0.8) } else { b };

    let mut heads = Vec::new();
    if arrow_start {
        heads.push(arrowhead(a, d, head, half_w, perp));
    }
    if arrow_end {
        heads.push(arrowhead(b, -d, head, half_w, perp));
    }
    ArrowShape {
        line: vec![line_a, line_b],
        heads,
    }
}

/// A line strip ([`crate::editor::polyline_builder::PolylineBuilder`]) with optional filled
/// arrowheads at its two ends only, each sized and aimed by its end segment as [`build`]
/// sizes a single line's. Two points draw exactly what [`build`] draws.
pub fn build_polyline(
    points: &[Point],
    width: f64,
    arrow_start: bool,
    arrow_end: bool,
) -> ArrowShape {
    let n = points.len();
    match n {
        0 => return ArrowShape::default(),
        1 => return build(points[0], points[0], width, false, false),
        2 => return build(points[0], points[1], width, arrow_start, arrow_end),
        _ => {}
    }

    let start = points[0];
    let end = points[n - 1];
    let start_head = if arrow_start {
        head(points[1], start, width)
    } else {
        None
    };
    let end_head = if arrow_end {
        head(points[n - 2], end, width)
    } else {
        None
    };

    let line = std::iter::once(start_head.map_or(start, |(_, line_end)| line_end))
        .chain(points[1..n - 1].iter().copied())
        .chain(std::iter::once(
            end_head.map_or(end, |(_, line_end)| line_end),
        ))
        .collect();
    let heads = start_head
        .into_iter()
        .chain(end_head)
        .map(|(triangle, _)| triangle)
        .collect();
    ArrowShape { line, heads }
}

/// Snap the drag endpoint to the nearest 45° step around the start (Shift).
pub fn snap_to_45(origin: Point, p: Point) -> Point {
    let v = p - origin;
    if v.length() < 0.01 {
        return p;
    }
    let step = PI / 4.0;
    let snapped = round_half_even(v.y.atan2(v.x) / step) * step;
    origin + Vector::new(snapped.cos(), snapped.sin()) * v.length()
}

/// Desired head ≈ max(10, 3.5·width), but never longer than ~half the line — computed as
/// min(max(...)) because the two bounds can cross on short drags.
fn head_length(width: f64, len: f64) -> f64 {
    (width * 3.5).max(10.0).min(len * 0.45)
}

/// The arrowhead at `tip` of the segment arriving from `from`, and where the stroked line
/// should stop under it; `None` for a segment too short to aim.
fn head(from: Point, tip: Point, width: f64) -> Option<(Triangle, Point)> {
    let d = tip - from;
    let len = d.length();
    if len < 0.01 {
        return None;
    }
    let d = d / len;
    let perp = Vector::new(-d.y, d.x);
    let head = head_length(width, len);
    Some((
        arrowhead(tip, -d, head, head * 0.45, perp),
        tip - d * (head * 0.8),
    ))
}

/// Closed triangle with its apex at `tip`, opening along `inward` (unit vector pointing
/// back along the line).
fn arrowhead(tip: Point, inward: Vector, length: f64, half_width: f64, perp: Vector) -> Triangle {
    let b1 = tip + inward * length + perp * half_width;
    let b2 = tip + inward * length - perp * half_width;
    [tip, b1, b2]
}

/// Inside or on the edge of the triangle, whichever way it winds.
fn triangle_contains(t: &Triangle, p: Point) -> bool {
    let d1 = (t[1] - t[0]).cross(p - t[0]);
    let d2 = (t[2] - t[1]).cross(p - t[1]);
    let d3 = (t[0] - t[2]).cross(p - t[2]);
    let has_negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_negative && has_positive)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from ArrowGeometryTests.cs.

    const WIDTH: f64 = 3.0;
    const STRIP: [Point; 3] = [
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(100.0, 100.0),
    ];

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    #[test]
    fn build_polyline_of_two_points_is_the_single_line() {
        let single = build(STRIP[0], STRIP[1], WIDTH, false, true);

        let strip = build_polyline(&STRIP[..2], WIDTH, false, true);

        assert_eq!(strip.bounds(), single.bounds());
        assert_eq!(strip, single);
    }

    #[test]
    fn build_polyline_without_arrowheads_runs_through_every_point() {
        let g = build_polyline(&STRIP, WIDTH, false, false);

        assert_eq!(g.part_count(), 1);
        assert_eq!(g.line, STRIP.to_vec());
        assert_eq!(g.bounds(), Rect::new(0.0, 0.0, 100.0, 100.0));
    }

    #[test]
    fn build_polyline_puts_arrowheads_at_the_ends_only() {
        for (arrow_start, arrow_end, expected_parts) in [
            (false, false, 1),
            (true, false, 2),
            (false, true, 2),
            (true, true, 3),
        ] {
            let g = build_polyline(&STRIP, WIDTH, arrow_start, arrow_end);

            assert_eq!(g.part_count(), expected_parts, "{arrow_start} {arrow_end}");
            assert_eq!(g.line.len(), STRIP.len());
        }
    }

    #[test]
    fn build_polyline_is_never_a_filled_polygon() {
        // Inside the triangle the three points would close into.
        let inside = Point::new(70.0, 30.0);

        assert!(!build_polyline(&STRIP, WIDTH, false, false).fill_contains(inside));
    }

    #[test]
    fn build_polyline_aims_the_end_arrowhead_along_the_last_segment() {
        let g = build_polyline(&STRIP, WIDTH, false, true);
        let head = g.heads[0]
            .iter()
            .fold(Rect::EMPTY, |r, p| r.union_point(*p));

        // The last segment runs straight down to (100, 100): the head hangs above the tip,
        // centred on x = 100.
        assert_close(head.bottom(), 100.0);
        assert_close(head.x + head.width / 2.0, 100.0);
        assert!(head.top() < 100.0);
        assert!(g.fill_contains(Point::new(100.0, 99.0)));
    }

    #[test]
    fn build_polyline_of_a_point_or_nothing_does_not_fail() {
        let point = build_polyline(&[Point::new(5.0, 5.0)], WIDTH, true, true);
        assert_eq!(point.line, vec![Point::new(5.0, 5.0); 2]);
        assert!(point.heads.is_empty());

        let nothing = build_polyline(&[], WIDTH, true, true);
        assert_eq!(nothing.part_count(), 0);
        assert!(nothing.bounds().is_empty());
    }

    #[test]
    fn build_polyline_skips_the_arrowhead_of_a_zero_length_end_segment() {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 0.0),
        ];

        assert_eq!(build_polyline(&points, WIDTH, false, true).part_count(), 1);
    }

    #[test]
    fn build_shortens_the_line_under_each_head() {
        let g = build(
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            WIDTH,
            true,
            true,
        );

        // head = max(10, 3.5 * 3) = 10.5, the line stops 0.8 of it short of each tip.
        assert_close(g.line[0].x, 8.4);
        assert_close(g.line[1].x, 91.6);
        assert_eq!(g.heads[0][0], Point::new(0.0, 0.0));
        assert_eq!(g.heads[1][0], Point::new(100.0, 0.0));
    }

    #[test]
    fn snap_to_45_rounds_to_the_nearest_eighth_turn() {
        let o = Point::new(10.0, 10.0);

        let p = snap_to_45(o, Point::new(110.0, 20.0));
        assert_close(p.y, 10.0);

        let d = snap_to_45(o, Point::new(60.0, 56.0));
        assert_close(d.x - o.x, d.y - o.y);

        assert_eq!(snap_to_45(o, o), o);
    }
}
