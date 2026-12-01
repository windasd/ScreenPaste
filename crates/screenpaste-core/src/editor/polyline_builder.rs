//! The line tool's strip mode, Snipaste-style (C# `PolylineBuilder.cs`): a press released
//! without really moving (a click) starts a strip at that point, each further click adds a
//! point, and the last segment follows the cursor until the strip is finished (right-click,
//! Esc, Enter or a double-click). Shift snaps each segment to 45 degrees about its own
//! start. A strip of a single point, or one too small to see, is dropped. Immutable, in
//! region-local px; the window draws it with
//! [`crate::editor::arrow_geometry::build_polyline`].

use crate::editor::arrow_geometry::snap_to_45;
use crate::geom::{Point, Rect};

#[derive(Debug, Clone, PartialEq)]
pub struct PolylineBuilder {
    /// Never empty.
    points: Vec<Point>,
}

impl PolylineBuilder {
    /// A press released less than this far away is a click (the line tool's drag
    /// threshold): it starts a strip instead of drawing a line.
    pub const CLICK_TOLERANCE: f64 = 8.0;
    /// A point this close to the last one is the same point: a double-click's second
    /// press, or a jittery click.
    pub const MIN_STEP: f64 = 2.0;

    pub fn start(first: Point) -> PolylineBuilder {
        PolylineBuilder {
            points: vec![first],
        }
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    pub fn last(&self) -> Point {
        self.points[self.points.len() - 1]
    }

    /// Fewer than two points, or all of them inside a box smaller than a click on both
    /// sides: nothing worth keeping.
    pub fn is_degenerate(&self) -> bool {
        let bounds = self.bounds();
        self.points.len() < 2
            || (bounds.width < Self::CLICK_TOLERANCE && bounds.height < Self::CLICK_TOLERANCE)
    }

    /// The smallest rectangle holding every point.
    pub fn bounds(&self) -> Rect {
        let first = self.points[0];
        self.points
            .iter()
            .fold(Rect::from_points(first, first), |r, p| r.union_point(*p))
    }

    /// The strip with `p` added (snapped to 45 degrees about the last point when `snap`);
    /// unchanged when it lands on the last point.
    pub fn add(&self, p: Point, snap: bool) -> PolylineBuilder {
        let at = self.constrain(p, snap);
        if (at - self.last()).length() < Self::MIN_STEP {
            return self.clone();
        }
        PolylineBuilder {
            points: self.points.iter().copied().chain([at]).collect(),
        }
    }

    /// What to draw while the pointer is at `cursor`: the points, then the segment from the
    /// last one to the (snapped) cursor.
    pub fn preview(&self, cursor: Point, snap: bool) -> Vec<Point> {
        self.add(cursor, snap).points
    }

    /// The finished strip's points, or `None` when it is degenerate.
    pub fn finish(&self) -> Option<&[Point]> {
        (!self.is_degenerate()).then_some(self.points.as_slice())
    }

    /// True when a press at `press` released at `release` is a click rather than a drag.
    pub fn is_click(press: Point, release: Point) -> bool {
        (release - press).length() < Self::CLICK_TOLERANCE
    }

    fn constrain(&self, p: Point, snap: bool) -> Point {
        if snap { snap_to_45(self.last(), p) } else { p }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from PolylineBuilderTests.cs.

    const ORIGIN: Point = Point::new(10.0, 20.0);

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 5e-7, "{actual} != {expected}");
    }

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    // ------------------------------------------------------------ start ---

    #[test]
    fn start_holds_the_first_point_and_is_not_yet_a_line() {
        let strip = PolylineBuilder::start(ORIGIN);

        assert_eq!(strip.points(), [ORIGIN]);
        assert_eq!(strip.last(), ORIGIN);
        assert!(strip.is_degenerate());
    }

    // ------------------------------------------------------------ adding ---

    #[test]
    fn add_appends_the_point() {
        let strip = PolylineBuilder::start(ORIGIN)
            .add(p(60.0, 20.0), false)
            .add(p(60.0, 90.0), false);

        assert_eq!(strip.points(), [ORIGIN, p(60.0, 20.0), p(60.0, 90.0)]);
        assert!(!strip.is_degenerate());
    }

    #[test]
    fn add_leaves_the_earlier_strip_alone() {
        let start = PolylineBuilder::start(ORIGIN);

        let longer = start.add(p(80.0, 20.0), false);

        assert_eq!(start.points().len(), 1);
        assert_eq!(longer.points().len(), 2);
    }

    #[test]
    fn add_with_snap_puts_the_segment_on_a_multiple_of_45_degrees() {
        // 100 right and 10 down is nearest to horizontal.
        let strip = PolylineBuilder::start(ORIGIN).add(p(ORIGIN.x + 100.0, ORIGIN.y + 10.0), true);

        assert_close(strip.last().y, ORIGIN.y);
        assert!(strip.last().x > ORIGIN.x);
    }

    #[test]
    fn add_with_snap_snaps_each_segment_about_its_own_start() {
        // Arrange: a first, unsnapped segment that ends off the start's 45-degree lines.
        let corner = p(73.0, 41.0);
        let strip = PolylineBuilder::start(ORIGIN).add(corner, false);

        // Act: nearly diagonal from the corner.
        let strip = strip.add(p(corner.x + 50.0, corner.y + 46.0), true);

        // Assert: diagonal about the corner, not about the strip's start.
        let last = strip.last();
        assert_close(last.x - corner.x, last.y - corner.y);
        assert_eq!(strip.points()[1], corner);
    }

    #[test]
    fn add_without_snap_keeps_the_point_as_clicked() {
        let at = p(73.0, 41.0);

        assert_eq!(PolylineBuilder::start(ORIGIN).add(at, false).last(), at);
    }

    #[test]
    fn add_the_same_point_again_is_ignored() {
        // A double-click's second press lands where the first one added a point.
        let strip = PolylineBuilder::start(ORIGIN).add(p(80.0, 20.0), false);

        let again = strip.add(p(80.5, 20.5), false);

        assert_eq!(again.points(), strip.points());
    }

    // ------------------------------------------------------------ preview ---

    #[test]
    fn preview_ends_at_the_cursor_without_adding_it() {
        let strip = PolylineBuilder::start(ORIGIN).add(p(80.0, 20.0), false);
        let cursor = p(95.0, 70.0);

        let preview = strip.preview(cursor, false);

        assert_eq!(preview, vec![ORIGIN, p(80.0, 20.0), cursor]);
        assert_eq!(strip.points().len(), 2);
    }

    #[test]
    fn preview_with_snap_snaps_the_segment_to_the_cursor() {
        let strip = PolylineBuilder::start(ORIGIN);

        let preview = strip.preview(p(ORIGIN.x + 4.0, ORIGIN.y + 90.0), true);

        assert_close(preview[preview.len() - 1].x, ORIGIN.x);
    }

    #[test]
    fn preview_at_the_last_point_is_just_the_points() {
        let strip = PolylineBuilder::start(ORIGIN).add(p(80.0, 20.0), false);

        assert_eq!(strip.preview(p(80.0, 20.0), false), strip.points());
    }

    // ------------------------------------------------------------ finishing ---

    #[test]
    fn finish_with_a_single_point_is_discarded() {
        assert_eq!(PolylineBuilder::start(ORIGIN).finish(), None);
    }

    #[test]
    fn finish_with_two_or_more_points_gives_the_points() {
        let strip = PolylineBuilder::start(ORIGIN)
            .add(p(80.0, 20.0), false)
            .add(p(80.0, 90.0), false);

        assert_eq!(strip.finish(), Some(strip.points()));
    }

    #[test]
    fn finish_with_a_strip_too_small_to_see_is_discarded() {
        let strip = PolylineBuilder::start(ORIGIN).add(p(ORIGIN.x + 4.0, ORIGIN.y + 3.0), false);

        assert!(strip.is_degenerate());
        assert_eq!(strip.finish(), None);
    }

    #[test]
    fn finish_with_a_straight_strip_long_enough_on_one_axis_is_kept() {
        let strip = PolylineBuilder::start(ORIGIN).add(p(ORIGIN.x + 40.0, ORIGIN.y), false);

        assert!(strip.finish().is_some());
    }

    #[test]
    fn is_click_is_a_press_released_without_really_moving() {
        for (dx, dy, expected) in [
            (0.0, 0.0, true),
            (5.0, 5.0, true),
            (7.9, 0.0, true),
            (8.0, 0.0, false),
            (30.0, 12.0, false),
        ] {
            assert_eq!(
                PolylineBuilder::is_click(ORIGIN, p(ORIGIN.x + dx, ORIGIN.y + dy)),
                expected,
                "({dx}, {dy})"
            );
        }
    }

    // ------------------------------------------------------------ bounds ---

    #[test]
    fn bounds_covers_every_point() {
        let strip = PolylineBuilder::start(p(50.0, 60.0))
            .add(p(10.0, 90.0), false)
            .add(p(120.0, 30.0), false);

        assert_eq!(strip.bounds(), Rect::new(10.0, 30.0, 110.0, 60.0));
    }

    #[test]
    fn bounds_of_a_single_point_is_that_point() {
        assert_eq!(
            PolylineBuilder::start(ORIGIN).bounds(),
            Rect::from_points(ORIGIN, ORIGIN)
        );
    }
}
