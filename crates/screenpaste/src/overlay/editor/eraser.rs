//! The eraser tool (C# `CaptureOverlayWindow.Eraser.cs`). Dragging it removes every
//! annotation it passes over: ink, lines and shapes when it touches their outline (a filled
//! shape anywhere inside), everything else when it reaches their bounds. One drag is one undo
//! step, and undo puts everything back at its old depth. A right-click clears what overlaps
//! the UI element under the cursor, or everything when clicked outside the region.

use screenpaste_core::editor::annotation::{Annotation, AnnotationKind};
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::tool_kind::ShapeKind;
use screenpaste_core::geom::{Point, Rect};

use super::draw::Drag;
use super::{Editor, near_polyline};

impl Editor {
    /// A press with the eraser at `p`.
    pub(super) fn begin_erase(&mut self, p: Point) {
        let mut removed = Vec::new();
        self.erase_at(&mut removed, p);
        self.drag = Some(Drag::Erase { removed, last: p });
    }

    /// Erase at points along the segment, close enough together that a fast drag leaves no
    /// gaps.
    pub(super) fn erase_along(
        &mut self,
        removed: &mut Vec<(usize, Annotation)>,
        from: Point,
        to: Point,
    ) {
        let d = to - from;
        let step = (self.defaults.eraser_width / 4.0).max(1.0);
        let n = (d.length() / step).ceil() as usize;
        if n == 0 {
            self.erase_at(removed, to);
            return;
        }
        for i in 1..=n {
            self.erase_at(removed, from + d * (i as f64 / n as f64));
        }
    }

    fn erase_at(&mut self, removed: &mut Vec<(usize, Annotation)>, p: Point) {
        let radius = self.defaults.eraser_width / 2.0;
        while let Some(i) = self
            .doc
            .list
            .iter()
            .rposition(|a| eraser_touches(a, p, radius))
        {
            let a = self.doc.list.remove(i);
            if self.selected == Some(a.id) {
                self.deselect();
            }
            removed.push((i, a));
        }
    }

    /// Right-click with the eraser: clear everything overlapping `area` (overlay-local), as
    /// one undo step.
    pub fn erase_within(&mut self, area: Rect) {
        let mut removed = Vec::new();
        while let Some(i) = self
            .doc
            .list
            .iter()
            .rposition(|a| a.bounds().intersects_with(&area))
        {
            let a = self.doc.list.remove(i);
            if self.selected == Some(a.id) {
                self.deselect();
            }
            removed.push((i, a));
        }
        self.record_removal(removed);
    }
}

/// A line, stroke or shape is touched on its outline (a filled shape anywhere on it); the
/// other annotations within their bounds.
pub(super) fn eraser_touches(a: &Annotation, p: Point, radius: f64) -> bool {
    match &a.kind {
        AnnotationKind::Stroke { points, style } => {
            near_polyline(points, p, radius + style.width / 2.0)
        }
        AnnotationKind::Line { points, style } => {
            near_polyline(points, p, radius + style.width / 2.0)
                || arrow_geometry::build_polyline(
                    points,
                    style.width,
                    style.arrow_start,
                    style.arrow_end,
                )
                .fill_contains(p)
        }
        AnnotationKind::Shape { frame, style } => {
            let reach = radius + style.width / 2.0;
            outline_distance(*frame, style.kind, p) <= reach
                || (style.filled && style.color.a > 0 && inside(*frame, style.kind, p))
        }
        _ => a.bounds().inflate(radius, radius).contains(p),
    }
}

/// Whether `p` lies inside the rectangle or ellipse filling `frame`.
fn inside(frame: Rect, kind: ShapeKind, p: Point) -> bool {
    match kind {
        ShapeKind::Ellipse => ellipse_radius(frame, p) <= 1.0,
        ShapeKind::Rectangle | ShapeKind::RoundedRectangle => frame.contains(p),
    }
}

/// How far `p` is from the outline of the shape filling `frame` (approximate for an
/// ellipse).
fn outline_distance(frame: Rect, kind: ShapeKind, p: Point) -> f64 {
    match kind {
        ShapeKind::Ellipse => {
            let r = (frame.width.min(frame.height) / 2.0).max(1.0);
            (ellipse_radius(frame, p) - 1.0).abs() * r
        }
        ShapeKind::Rectangle | ShapeKind::RoundedRectangle => {
            let dx = (frame.left() - p.x).max(p.x - frame.right());
            let dy = (frame.top() - p.y).max(p.y - frame.bottom());
            if dx <= 0.0 && dy <= 0.0 {
                // inside: the nearest edge
                (-dx).min(-dy)
            } else {
                dx.max(0.0).hypot(dy.max(0.0))
            }
        }
    }
}

/// `p`'s distance from the ellipse's centre, 1 on the outline.
fn ellipse_radius(frame: Rect, p: Point) -> f64 {
    let c = frame.center();
    let (rx, ry) = ((frame.width / 2.0).max(0.5), (frame.height / 2.0).max(0.5));
    ((p.x - c.x) / rx).hypot((p.y - c.y) / ry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rectangle_outline_is_touched_near_its_edges_only() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert!(outline_distance(r, ShapeKind::Rectangle, Point::new(1.0, 25.0)) <= 2.0);
        assert!(outline_distance(r, ShapeKind::Rectangle, Point::new(50.0, 25.0)) > 20.0);
        assert!(outline_distance(r, ShapeKind::Rectangle, Point::new(-3.0, 25.0)) <= 3.0);
    }

    #[test]
    fn an_ellipse_outline_is_one_on_its_edge() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!((ellipse_radius(r, Point::new(100.0, 50.0)) - 1.0).abs() < 1e-9);
        assert!(inside(r, ShapeKind::Ellipse, Point::new(50.0, 50.0)));
        assert!(!inside(r, ShapeKind::Ellipse, Point::new(2.0, 2.0)));
    }
}
