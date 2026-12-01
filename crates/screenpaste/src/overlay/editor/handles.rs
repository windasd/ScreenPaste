//! Reshaping the selected annotation by handles (C# `CaptureOverlayWindow.Handles.cs` and the
//! framed-source handles of `.Magnify.cs`). A rectangle or ellipse, a blur, a pasted image or
//! a number marker gets 8 handles ringing its box; Shift keeps its shape, which a pasted image
//! and a number marker always do. A line or strip gets a handle on each point; Shift snaps the
//! dragged segment to 45°. A magnifier gets 8 handles ringing its framed source. One drag is
//! one undo step, and Esc puts it back.

use screenpaste_core::editor::annotation::{Annotation, AnnotationKind};
use screenpaste_core::editor::annotation_frames;
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::handle_geometry;
use screenpaste_core::editor::number_marker;
use screenpaste_core::editor::pen_size_step;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect, Vector};
use screenpaste_core::rendering::magnify_geometry;

use super::draw::Drag;
use super::{Editor, MIN_SHAPE_SIZE, moved_enough};

const MIN_BLUR_SIZE: f64 = 6.0;
const MIN_STICKER_SIZE: f64 = 16.0;
const MIN_MAGNIFY_SOURCE: f64 = 6.0;

/// Which of the selected annotation's handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::overlay) enum HandleKind {
    /// One of the 8 around its box ([`handle_geometry`] order).
    Box,
    /// The one on a line's point.
    Point,
    /// One of the 8 around a magnifier's framed source.
    Source,
}

/// A handle and where it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::overlay) struct HandleSpot {
    pub kind: HandleKind,
    pub index: usize,
    pub rect: Rect,
}

impl Editor {
    /// The handles of the selected annotation, `size` px square.
    pub fn handles(&self, size: f64) -> Vec<HandleSpot> {
        let Some(a) = self.selected_annotation() else {
            return Vec::new();
        };
        let ring = |kind, frame: Rect| {
            handle_geometry::place(frame, size, true)
                .iter()
                .enumerate()
                .map(|(index, p)| HandleSpot {
                    kind,
                    index,
                    rect: Rect::new(p.x, p.y, size, size),
                })
                .collect::<Vec<_>>()
        };
        match &a.kind {
            AnnotationKind::Line { points, .. } => points
                .iter()
                .enumerate()
                .map(|(index, p)| HandleSpot {
                    kind: HandleKind::Point,
                    index,
                    rect: Rect::new(p.x - size / 2.0, p.y - size / 2.0, size, size),
                })
                .collect(),
            AnnotationKind::Magnify { spec, .. } => ring(HandleKind::Source, spec.source),
            _ => annotation_frames::frame_of(a)
                .filter(|_| annotation_frames::is_resizable(a))
                .map_or_else(Vec::new, |frame| ring(HandleKind::Box, frame)),
        }
    }

    /// The selected annotation's handle under `p`.
    pub fn handle_at(&self, p: Point, size: f64) -> Option<HandleSpot> {
        self.handles(size)
            .into_iter()
            .rev()
            .find(|h| h.rect.inflate(2.0, 2.0).contains(p))
    }

    /// A press on handle `spot` at `p`.
    pub fn begin_handle(&mut self, spot: HandleSpot, p: Point) {
        let Some(a) = self.selected_annotation().cloned() else {
            return;
        };
        self.drag = Some(Drag::Handle {
            id: a.id,
            kind: spot.kind,
            index: spot.index,
            grab: p,
            before: a,
        });
    }

    /// `before` reshaped by dragging its handle `index` by `drag`.
    pub(super) fn reshaped(
        &self,
        before: &Annotation,
        kind: HandleKind,
        index: usize,
        drag: Vector,
        shift: bool,
    ) -> Annotation {
        match (kind, &before.kind) {
            (HandleKind::Point, AnnotationKind::Line { points, .. }) => {
                let Some(start) = points.get(index) else {
                    return before.clone();
                };
                let mut p = *start + drag;
                if shift {
                    if let Some(n) = annotation_frames::neighbour(points, index) {
                        p = arrow_geometry::snap_to_45(n, p);
                    }
                }
                annotation_frames::with_line_point(before, index, p)
            }
            (HandleKind::Source, AnnotationKind::Magnify { view_origin, spec }) => {
                let source = handle_geometry::drag_edges(
                    spec.source,
                    index,
                    drag.x,
                    drag.y,
                    MIN_MAGNIFY_SOURCE,
                    self.region,
                );
                let mut next = *spec;
                next.source = source;
                let origin = magnify_geometry::reframe(*view_origin, spec, &next);
                Annotation {
                    id: before.id,
                    kind: AnnotationKind::Magnify {
                        view_origin: magnify_geometry::clamp_view_into(origin, &next, self.region),
                        spec: next,
                    },
                }
            }
            (HandleKind::Box, _) => {
                let Some(frame) = annotation_frames::frame_of(before) else {
                    return before.clone();
                };
                let (min, max) = size_limits(before);
                let keep = annotation_frames::keeps_aspect(before) || shift;
                let r = annotation_frames::resize(frame, index, drag, keep, min, max);
                annotation_frames::with_frame(before, r)
            }
            _ => before.clone(),
        }
    }

    /// Pull every magnifier's framed source back inside the region (after the region
    /// changed), as the C# overlay did; not an undo step of its own.
    pub fn clamp_magnifier_sources(&mut self) {
        let region = self.region;
        for a in &mut self.doc.list {
            if let AnnotationKind::Magnify { spec, .. } = &mut a.kind {
                spec.source = handle_geometry::clamp_into(spec.source, region, MIN_MAGNIFY_SOURCE);
            }
        }
    }

    /// The handle drag is over: one undo step, if it changed anything. A number marker's new
    /// size becomes the tool's, as its slider's would.
    pub(super) fn finish_handle(
        &mut self,
        id: screenpaste_core::editor::annotation::AnnotationId,
        before: Annotation,
    ) {
        let Some(after) = self.doc.get(id).cloned() else {
            return;
        };
        if !moved_enough(&before, &after) {
            self.doc.replace(before);
            return;
        }
        if let Some(spec) = number_marker::spec_of(&after) {
            self.defaults.number_size = spec.diameter;
        }
        self.record_change(before, after);
    }
}

/// How small, and how large, a handle drag may make `a`.
fn size_limits(a: &Annotation) -> (f64, f64) {
    match a.kind {
        AnnotationKind::Number { .. } => pen_size_step::range_of(ToolKind::Number)
            .map_or((MIN_SHAPE_SIZE, f64::INFINITY), |r| (r.min, r.max)),
        AnnotationKind::Sticker { .. } => (MIN_STICKER_SIZE, f64::INFINITY),
        AnnotationKind::Blur { .. } => (MIN_BLUR_SIZE, f64::INFINITY),
        _ => (MIN_SHAPE_SIZE, f64::INFINITY),
    }
}
