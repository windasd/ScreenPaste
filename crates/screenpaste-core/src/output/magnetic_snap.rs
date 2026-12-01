//! Port of `src/ScreenPaste/Output/MagneticSnap.cs`.
//!
//! Shift+drag on a pin (Snipaste's magnetic attach): an edge that comes within the threshold
//! of an edge of another pin, a window or a screen jumps onto it, lining up with it (left to
//! left) or butting against it (left to right). Each axis snaps on its own, so a corner snaps
//! when both do, and the nearest edge wins. An edge only pulls where the two rects overlap
//! (give or take the threshold) along the other axis, so a window far below does not drag
//! the pin sideways. Pure, so it is unit tested; physical screen px.

use crate::geom::Rect;

/// `rect` moved onto the nearest edges of `candidates` within `threshold`; its size never
/// changes.
pub fn snap(rect: Rect, candidates: &[Rect], threshold: f64) -> Rect {
    if rect.is_empty() || threshold <= 0.0 {
        return rect;
    }

    let (dx, dy) = candidates
        .iter()
        .filter(|c| !c.is_empty())
        .fold((None, None), |(dx, dy), c| {
            let dx = if overlaps(rect.top(), rect.bottom(), c.top(), c.bottom(), threshold) {
                nearer(
                    dx,
                    pull(rect.left(), rect.right(), c.left(), c.right(), threshold),
                )
            } else {
                dx
            };
            let dy = if overlaps(rect.left(), rect.right(), c.left(), c.right(), threshold) {
                nearer(
                    dy,
                    pull(rect.top(), rect.bottom(), c.top(), c.bottom(), threshold),
                )
            } else {
                dy
            };
            (dx, dy)
        });
    Rect::new(
        rect.x + dx.unwrap_or(0.0),
        rect.y + dy.unwrap_or(0.0),
        rect.width,
        rect.height,
    )
}

/// The shortest move, within the threshold, that puts one of the rect's two edges on one of
/// the candidate's; `None` when none is that close.
fn pull(start: f64, end: f64, other_start: f64, other_end: f64, threshold: f64) -> Option<f64> {
    [start, end]
        .into_iter()
        .flat_map(|edge| [other_start - edge, other_end - edge])
        .filter(|m| m.abs() <= threshold)
        .fold(None, |best, m| nearer(best, Some(m)))
}

fn nearer(current: Option<f64>, candidate: Option<f64>) -> Option<f64> {
    match (current, candidate) {
        (Some(now), Some(c)) if c.abs() < now.abs() => Some(c),
        (None, Some(c)) => Some(c),
        _ => current,
    }
}

/// Whether two spans along one axis overlap or come within the threshold.
fn overlaps(start: f64, end: f64, other_start: f64, other_end: f64, threshold: f64) -> bool {
    start <= other_end + threshold && end >= other_start - threshold
}

#[cfg(test)]
mod tests {
    //! Shift+drag on a pin (Snipaste's magnetic attach): an edge that comes within the
    //! threshold of another pin's or window's edge jumps onto it, either lining up with it or
    //! butting against it. Each axis snaps on its own, so a corner snaps when both do; the
    //! nearest edge wins; a candidate wins only where the two overlap along the other axis.
    //! All physical px.

    use super::*;

    const THRESHOLD: f64 = 10.0;
    const OTHER: Rect = Rect::new(0.0, 0.0, 100.0, 100.0);

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn snap_without_candidates_leaves_the_rect() {
        let rect = r(105.0, 20.0, 50.0, 50.0);

        assert_eq!(rect, snap(rect, &[], THRESHOLD));
    }

    #[test]
    fn snap_with_nothing_within_the_threshold_leaves_the_rect() {
        let rect = r(120.0, 20.0, 50.0, 50.0);

        assert_eq!(rect, snap(rect, &[OTHER], THRESHOLD));
    }

    #[test]
    fn snap_attaches_the_left_edge_to_the_right_edge_of_another() {
        let result = snap(r(105.0, 20.0, 50.0, 50.0), &[OTHER], THRESHOLD);

        assert_eq!(r(100.0, 20.0, 50.0, 50.0), result);
    }

    #[test]
    fn snap_attaches_the_right_edge_to_the_left_edge_of_another() {
        let result = snap(r(-58.0, 20.0, 50.0, 50.0), &[OTHER], THRESHOLD);

        assert_eq!(r(-50.0, 20.0, 50.0, 50.0), result);
    }

    #[test]
    fn snap_lines_up_edges_on_the_same_side() {
        // Inside the other one, 4 px from its left edge.
        let result = snap(r(4.0, 30.0, 50.0, 50.0), &[OTHER], THRESHOLD);

        assert_eq!(r(0.0, 30.0, 50.0, 50.0), result);
    }

    #[test]
    fn snap_snaps_a_corner_when_both_axes_are_close() {
        // Just below the other one and nearly lined up with its left edge.
        let result = snap(r(6.0, 104.0, 50.0, 50.0), &[OTHER], THRESHOLD);

        assert_eq!(r(0.0, 100.0, 50.0, 50.0), result);
    }

    #[test]
    fn snap_at_exactly_the_threshold_still_snaps() {
        let result = snap(r(110.0, 20.0, 50.0, 50.0), &[OTHER], THRESHOLD);

        assert_eq!(100.0, result.x);
    }

    #[test]
    fn snap_the_nearest_edge_wins() {
        let nearer = r(0.0, 0.0, 103.0, 100.0);

        let result = snap(r(105.0, 20.0, 50.0, 50.0), &[OTHER, nearer], THRESHOLD);

        assert_eq!(103.0, result.x);
    }

    #[test]
    fn snap_takes_each_axis_from_its_own_candidate() {
        // The tall one on the left catches the x; the wide one above catches the y.
        let left = r(0.0, 0.0, 100.0, 300.0);
        let above = r(120.0, 0.0, 300.0, 100.0);

        let result = snap(r(104.0, 106.0, 50.0, 50.0), &[left, above], THRESHOLD);

        assert_eq!(r(100.0, 100.0, 50.0, 50.0), result);
    }

    #[test]
    fn snap_ignores_an_edge_far_away_along_the_other_axis() {
        // Level with the other's right edge, but far below it.
        let rect = r(105.0, 500.0, 50.0, 50.0);

        assert_eq!(rect, snap(rect, &[OTHER], THRESHOLD));
    }

    #[test]
    fn snap_keeps_the_size() {
        let result = snap(r(6.0, 104.0, 50.0, 40.0), &[OTHER], THRESHOLD);

        assert_eq!(50.0, result.width);
        assert_eq!(40.0, result.height);
    }

    #[test]
    fn snap_skips_empty_candidates() {
        let rect = r(105.0, 20.0, 50.0, 50.0);

        assert_eq!(rect, snap(rect, &[Rect::EMPTY], THRESHOLD));
    }

    #[test]
    fn snap_with_a_zero_threshold_leaves_the_rect() {
        let rect = r(105.0, 20.0, 50.0, 50.0);

        assert_eq!(rect, snap(rect, &[OTHER], 0.0));
    }
}
