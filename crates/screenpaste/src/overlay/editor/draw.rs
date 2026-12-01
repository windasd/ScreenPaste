//! What a press, drag and release inside the region do while annotating (C#
//! `EditLayer_Preview*`, `Blur_Mouse*`, `Shape_*`, `Line_*`, `Magnify_*`, `Ink_*`): grab an
//! annotation (Ctrl: a copy of it), re-point a magnifier's framed source, or draw with the
//! tool. Shift squares a frame, straightens a pen stroke and keeps a move on one axis.

use screenpaste_core::editor::annotation::{Annotation, AnnotationId, AnnotationKind};
use screenpaste_core::editor::annotation_cloner;
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::axis_lock;
use screenpaste_core::editor::polyline_builder::PolylineBuilder;
use screenpaste_core::editor::shape_constraints;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect, Vector};
use screenpaste_core::rendering::magnify_geometry;

use super::handles::HandleKind;
use super::{Editor, MIN_SHAPE_SIZE, moved_enough};

/// A blur or magnifier frame smaller than this on a side is a stray click.
const MIN_REGION_FRAME: f64 = 6.0;
/// How far a Ctrl+press travels before it copies the annotation.
const CLONE_DRAG_THRESHOLD: f64 = 3.0;

/// What the pointer is doing while the left button is down.
pub(in crate::overlay) enum Drag {
    /// Framing a new shape, line, blur or magnifier from `start`.
    Frame { start: Point, current: Point },
    /// Inking a pen or highlighter stroke; Shift at the press makes it one straight segment.
    Ink { points: Vec<Point>, straight: bool },
    /// Moving annotation `id`, picked up at `grab`, as it was before; `copy` is a Ctrl+drag
    /// copy, recorded as added rather than moved.
    Move {
        id: AnnotationId,
        grab: Point,
        before: Annotation,
        copy: bool,
    },
    /// Ctrl held on `id`, not dragged far enough yet to copy it.
    ClonePending { id: AnnotationId, grab: Point },
    /// Moving a magnifier's framed source (re-points the enlarged view).
    MagnifySource {
        id: AnnotationId,
        grab: Point,
        before: Annotation,
    },
    /// Erasing: what this drag removed so far, each with its index, and where it last was.
    Erase {
        removed: Vec<(usize, Annotation)>,
        last: Point,
    },
    /// Reshaping annotation `id` by one of its handles.
    Handle {
        id: AnnotationId,
        kind: HandleKind,
        index: usize,
        grab: Point,
        before: Annotation,
    },
}

/// What became of a press inside the region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::overlay) enum Press {
    /// The editor took it.
    Taken,
    /// Empty space with no tool: the overlay moves the region (or runs the double-click
    /// action).
    Empty,
}

impl Editor {
    /// A left press at `p` inside the region.
    pub fn press(&mut self, p: Point, shift: bool, ctrl: bool, double: bool) -> Press {
        if self.text.as_ref().is_some_and(|t| t.contains(p)) {
            return Press::Taken; // typing on
        }
        self.commit_text();
        if self.tool == ToolKind::Eraser {
            self.begin_erase(p);
            return Press::Taken;
        }
        if self.strip.is_some() {
            if double {
                self.finish_strip();
            } else {
                self.strip_add(p, shift);
            }
            return Press::Taken;
        }
        if ctrl && self.press_clone(p) {
            return Press::Taken;
        }
        if self.press_grab(p, double) {
            return Press::Taken;
        }
        self.deselect();
        self.press_tool(p, shift)
    }

    /// Ctrl+press on an annotation: select it, and copy it once the press moves.
    fn press_clone(&mut self, p: Point) -> bool {
        let Some(hit) = self.annotation_at(p).map(|a| (a.id, layer_is_magnify(a))) else {
            return false;
        };
        // Over a magnifier's framed source the press re-points that magnifier, as without Ctrl.
        if !hit.1 && self.magnify_source_at(p).is_some() {
            return false;
        }
        self.select(hit.0);
        self.drag = Some(Drag::ClonePending { id: hit.0, grab: p });
        true
    }

    /// A press on an annotation picks it up (a double-click on text types it again); a press
    /// on a magnifier's framed source re-points it.
    fn press_grab(&mut self, p: Point, double: bool) -> bool {
        let hit = self.grabbable_at(p).cloned();
        if !hit.as_ref().is_some_and(layer_is_magnify) {
            if let Some(mag) = self.magnify_source_at(p).cloned() {
                if hit.is_none() || self.tool != ToolKind::Number {
                    self.select(mag.id);
                    self.drag = Some(Drag::MagnifySource {
                        id: mag.id,
                        grab: p,
                        before: mag,
                    });
                    return true;
                }
            }
        }
        let Some(a) = hit else {
            return false;
        };
        if double && matches!(a.kind, AnnotationKind::Text { .. }) {
            self.reopen_text(a.id);
            return true;
        }
        self.select(a.id);
        self.drag = Some(Drag::Move {
            id: a.id,
            grab: p,
            before: a,
            copy: false,
        });
        true
    }

    /// A press on empty space: draw with the tool.
    fn press_tool(&mut self, p: Point, shift: bool) -> Press {
        self.drag = match self.tool {
            ToolKind::None => return Press::Empty,
            ToolKind::Sticker | ToolKind::Eraser => None,
            ToolKind::MarkerPen | ToolKind::Highlighter => Some(Drag::Ink {
                points: vec![p],
                straight: shift,
            }),
            ToolKind::Shape | ToolKind::Line | ToolKind::Blur | ToolKind::Magnify => {
                Some(Drag::Frame {
                    start: p,
                    current: p,
                })
            }
            ToolKind::Number => {
                self.place_number(p);
                None
            }
            ToolKind::Text => {
                self.start_text(p);
                None
            }
        };
        Press::Taken
    }

    /// The pointer moved to `p` with the button down.
    pub fn drag_to(&mut self, p: Point, shift: bool) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        match &mut drag {
            Drag::Frame { current, .. } => *current = p,
            Drag::Ink { points, straight } => {
                if *straight {
                    let start = points[0];
                    let end = if shift && self.tool == ToolKind::Highlighter {
                        arrow_geometry::snap_to_45(start, p)
                    } else {
                        p
                    };
                    *points = vec![start, end];
                } else {
                    points.push(p);
                }
            }
            Drag::Move { grab, before, .. } => {
                let moved = before.translated(move_delta(*grab, p, shift));
                self.doc.replace(moved);
            }
            Drag::ClonePending { id, grab } => {
                if p.distance_to(*grab) >= CLONE_DRAG_THRESHOLD {
                    if let Some(next) = self.start_clone_drag(*id, *grab) {
                        drag = next;
                        self.drag = Some(drag);
                        return self.drag_to(p, shift);
                    }
                }
            }
            Drag::MagnifySource { grab, before, .. } => {
                let moved = self.moved_source(before, move_delta(*grab, p, shift));
                self.doc.replace(moved);
            }
            Drag::Erase { removed, last } => {
                let from = *last;
                *last = p;
                self.erase_along(removed, from, p);
            }
            Drag::Handle {
                kind,
                index,
                grab,
                before,
                ..
            } => {
                let reshaped = self.reshaped(before, *kind, *index, p - *grab, shift);
                self.doc.replace(reshaped);
            }
        }
        self.drag = Some(drag);
    }

    /// The button was released at `p`.
    pub fn release(&mut self, p: Point, shift: bool) {
        let Some(drag) = self.drag.take() else { return };
        match drag {
            Drag::Frame { start, .. } => self.release_frame(start, p, shift),
            Drag::Ink { points, .. } => {
                let highlighter = self.tool == ToolKind::Highlighter;
                self.add(Annotation::new(AnnotationKind::Stroke {
                    points,
                    style: self.stroke_style(highlighter),
                }));
            }
            Drag::Move {
                id,
                before,
                copy: true,
                ..
            } => self.record_inserted_copy(id, before),
            Drag::Move { id, before, .. } | Drag::MagnifySource { id, before, .. } => {
                if let Some(after) = self.doc.get(id).cloned() {
                    if moved_enough(&before, &after) {
                        self.record_change(before, after);
                    } else {
                        self.doc.replace(before);
                    }
                }
            }
            Drag::ClonePending { .. } => {}
            Drag::Erase { removed, .. } => self.record_removal(removed),
            Drag::Handle { id, before, .. } => self.finish_handle(id, before),
        }
        self.history.seal();
    }

    /// Esc during a handle or framed-source drag: put the annotation back. False when no
    /// such drag is going on.
    pub fn cancel_reshape(&mut self) -> bool {
        match self.drag.take() {
            Some(Drag::Handle { before, .. } | Drag::MagnifySource { before, .. }) => {
                self.doc.replace(before);
                true
            }
            other => {
                self.drag = other;
                false
            }
        }
    }

    /// Whether a handle or framed-source drag is going on (Esc cancels it first).
    pub fn reshaping(&self) -> bool {
        matches!(
            self.drag,
            Some(Drag::Handle { .. } | Drag::MagnifySource { .. })
        )
    }

    fn release_frame(&mut self, start: Point, end: Point, square: bool) {
        if self.tool == ToolKind::Line && PolylineBuilder::is_click(start, end) {
            self.start_strip(start, end);
            return;
        }
        if let Some(a) = self.framed(start, end, square) {
            self.add(a);
        }
    }

    /// The annotation a framing drag from `start` to `end` makes, or `None` for a stray click.
    fn framed(&self, start: Point, end: Point, square: bool) -> Option<Annotation> {
        let frame = shape_constraints::frame(start, end, square);
        match self.tool {
            ToolKind::Shape if frame.width >= MIN_SHAPE_SIZE && frame.height >= MIN_SHAPE_SIZE => {
                Some(self.new_shape(frame))
            }
            ToolKind::Line if start.distance_to(end) >= MIN_SHAPE_SIZE => {
                let end = if square {
                    arrow_geometry::snap_to_45(start, end)
                } else {
                    end
                };
                Some(Annotation::new(AnnotationKind::Line {
                    points: vec![start, end],
                    style: self.tool_line_style(),
                }))
            }
            ToolKind::Blur => {
                let frame = frame.intersect(&self.region);
                big_region_frame(frame).then(|| self.new_blur(frame))
            }
            ToolKind::Magnify => {
                let source = frame.intersect(&self.region);
                if !big_region_frame(source) {
                    return None;
                }
                let spec = self.tool_magnify_spec(source);
                let view_origin = magnify_geometry::place(&spec, self.region);
                Some(Annotation::new(AnnotationKind::Magnify {
                    view_origin,
                    spec,
                }))
            }
            _ => None,
        }
    }

    /// A rectangle or ellipse in the shape tool's style over `frame`.
    pub fn new_shape(&self, frame: Rect) -> Annotation {
        Annotation::new(AnnotationKind::Shape {
            frame,
            style: self.tool_shape_style(),
        })
    }

    /// A blur in the blur tool's kind and strength over `frame`.
    pub fn new_blur(&self, frame: Rect) -> Annotation {
        Annotation::new(AnnotationKind::Blur {
            frame,
            spec: self.tool_blur_spec(),
        })
    }

    /// What a framing drag shows right now: the shape or line it makes, or for a blur or
    /// magnifier the dashed frame (`Err`), as the C# previews were.
    pub fn frame_preview(&self, shift: bool) -> Option<Result<Annotation, Rect>> {
        match &self.drag {
            Some(Drag::Frame { start, current }) => match self.tool {
                ToolKind::Blur | ToolKind::Magnify => {
                    Some(Err(shape_constraints::frame(*start, *current, shift)))
                }
                _ => self.framed(*start, *current, shift).map(Ok),
            },
            Some(Drag::Ink { points, .. }) => Some(Ok(Annotation::new(AnnotationKind::Stroke {
                points: points.clone(),
                style: self.stroke_style(self.tool == ToolKind::Highlighter),
            }))),
            _ => None,
        }
    }

    /// The topmost magnifier whose framed source contains `p`.
    pub fn magnify_source_at(&self, p: Point) -> Option<&Annotation> {
        self.doc.list.iter().rev().find(
            |a| matches!(&a.kind, AnnotationKind::Magnify { spec, .. } if spec.source.contains(p)),
        )
    }

    /// The magnifier `before` with its framed source moved by `delta`, kept on the region.
    fn moved_source(&self, before: &Annotation, delta: Vector) -> Annotation {
        let AnnotationKind::Magnify { view_origin, spec } = &before.kind else {
            return before.clone();
        };
        let s = spec.source;
        let r = self.region;
        let x = (s.x + delta.x).clamp(r.x, (r.right() - s.width).max(r.x));
        let y = (s.y + delta.y).clamp(r.y, (r.bottom() - s.height).max(r.y));
        let mut spec = *spec;
        spec.source = Rect::new(x, y, s.width, s.height);
        Annotation {
            id: before.id,
            kind: AnnotationKind::Magnify {
                view_origin: *view_origin,
                spec,
            },
        }
    }

    /// The Ctrl+press really moved: a copy goes just above the original, selected, and the
    /// ordinary move drags it from here on.
    fn start_clone_drag(&mut self, id: AnnotationId, grab: Point) -> Option<Drag> {
        let index = self.doc.index_of(id)?;
        let copy = annotation_cloner::clone(&self.doc.list[index], Vector::new(0.0, 0.0));
        let copy_id = copy.id;
        self.doc.list.insert(index + 1, copy.clone());
        self.select(copy_id);
        Some(Drag::Move {
            id: copy_id,
            grab,
            before: copy,
            copy: true,
        })
    }

    /// A Ctrl+drag copy, already in the list, is one undo step that adds it where it is now.
    fn record_inserted_copy(&mut self, id: AnnotationId, _start: Annotation) {
        let Some(index) = self.doc.index_of(id) else {
            return;
        };
        let a = self.doc.list.remove(index);
        self.insert_recorded(index, a);
    }
}

/// The pointer's travel since `grab`; Shift keeps a move on the axis it has travelled
/// further along.
pub(super) fn move_delta(grab: Point, p: Point, shift: bool) -> Vector {
    let (dx, dy) = (p.x - grab.x, p.y - grab.y);
    let (dx, dy) = if shift {
        axis_lock::apply(dx, dy)
    } else {
        (dx, dy)
    };
    Vector::new(dx, dy)
}

fn big_region_frame(r: Rect) -> bool {
    !r.is_empty() && r.width >= MIN_REGION_FRAME && r.height >= MIN_REGION_FRAME
}

fn layer_is_magnify(a: &Annotation) -> bool {
    matches!(a.kind, AnnotationKind::Magnify { .. })
}
