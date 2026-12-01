//! The annotating half of a capture: the annotations with their undo history, the current
//! tool with its look (from the tool defaults), the selected annotation, the text being typed
//! and the line strip being clicked out (C# `CaptureOverlayWindow.xaml.cs`, `.Tools.cs`,
//! `.Number.cs`, `.History.cs` minus the snip context).
//!
//! Every coordinate is the capture's (overlay-local physical px, indexing the screenshot);
//! the region only clips where drawing starts. The list is kept in the C# layer order
//! (shapes, lines and numbers; stickers; ink; text; blur; magnifiers), so drawing it in order
//! and hit-testing it backwards matches the C# hosts.

mod clone;
mod draw;
mod eraser;
mod handles;
mod strip;
mod styles;
mod text;

use screenpaste_core::editor::annotation::{Annotation, AnnotationId, AnnotationKind};
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::edit_history::{EditHistory, MergeKey};
use screenpaste_core::editor::number_marker;
use screenpaste_core::editor::number_sequence::NumberSequence;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect, Vector};

pub(super) use self::draw::{Drag, Press};
pub(super) use self::handles::HandleKind;
pub(super) use self::strip::LineStrip;
pub(super) use self::text::TextEdit;

/// Smaller drags are dropped; Shift+wheel stops here (C# `MinShapeSize`).
pub(super) const MIN_SHAPE_SIZE: f64 = 4.0;
/// How far from a thin annotation's line a press still picks it up.
const PICK_SLOP: f64 = 4.0;
/// Less than this is a click, not a move.
const MIN_MOVE: f64 = 0.5;

/// What the history's commands act on: the annotations, and the number the next marker
/// gets (undoing a marker gives its number back).
pub(super) struct Doc {
    pub list: Vec<Annotation>,
    pub numbers: NumberSequence,
}

impl Doc {
    pub fn index_of(&self, id: AnnotationId) -> Option<usize> {
        self.list.iter().position(|a| a.id == id)
    }

    pub fn get(&self, id: AnnotationId) -> Option<&Annotation> {
        self.list.iter().find(|a| a.id == id)
    }

    /// Put `a` in place of the annotation with its id.
    pub fn replace(&mut self, a: Annotation) {
        if let Some(i) = self.index_of(a.id) {
            self.list[i] = a;
        }
    }

    /// Insert `a` at `index` unless it is there already.
    fn restore(&mut self, index: usize, a: &Annotation) {
        if self.index_of(a.id).is_none() {
            self.list.insert(index.min(self.list.len()), a.clone());
        }
    }

    /// Where `a` goes to be on top of its layer.
    fn top_of_layer(&self, a: &Annotation) -> usize {
        let layer = layer_of(a);
        self.list
            .iter()
            .rposition(|x| layer_of(x) <= layer)
            .map_or(0, |i| i + 1)
    }
}

/// The C# host an annotation lives in, bottom to top: shapes (lines and numbers too),
/// stickers, ink, text, blur, magnifiers.
pub(super) fn layer_of(a: &Annotation) -> u8 {
    match a.kind {
        AnnotationKind::Shape { .. }
        | AnnotationKind::Line { .. }
        | AnnotationKind::Number { .. } => 0,
        AnnotationKind::Sticker { .. } => 1,
        AnnotationKind::Stroke { .. } => 2,
        AnnotationKind::Text { .. } => 3,
        AnnotationKind::Blur { .. } => 4,
        AnnotationKind::Magnify { .. } => 5,
    }
}

/// Distance from `p` to the segment `a`–`b`.
pub(super) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 == 0.0 {
        return p.distance_to(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance_to(a + ab * t)
}

pub(super) fn near_polyline(points: &[Point], p: Point, reach: f64) -> bool {
    match points {
        [] => false,
        [only] => p.distance_to(*only) <= reach,
        _ => points
            .windows(2)
            .any(|w| segment_distance(p, w[0], w[1]) <= reach),
    }
}

/// Whether a press at `p` lands on `a`: thin things (ink, lines, outlines) near their line,
/// filled things anywhere inside, a magnifier on its enlarged view.
pub(super) fn hits(a: &Annotation, p: Point) -> bool {
    match &a.kind {
        AnnotationKind::Stroke { points, style } => {
            near_polyline(points, p, style.width / 2.0 + PICK_SLOP)
        }
        AnnotationKind::Line { points, style } => {
            near_polyline(points, p, style.width / 2.0 + PICK_SLOP)
                || arrow_geometry::build_polyline(
                    points,
                    style.width,
                    style.arrow_start,
                    style.arrow_end,
                )
                .fill_contains(p)
        }
        AnnotationKind::Shape { frame, style } if !style.filled => {
            let reach = style.width / 2.0 + PICK_SLOP;
            frame.inflate(reach, reach).contains(p)
                && !frame
                    .inflate(-reach - style.width / 2.0, -reach - style.width / 2.0)
                    .contains(p)
        }
        _ => a.bounds().contains(p),
    }
}

pub(super) struct Editor {
    pub doc: Doc,
    pub history: EditHistory<Doc>,
    pub tool: ToolKind,
    /// The tools' current look; written back to the settings when the capture ends.
    pub defaults: ToolDefaults,
    pub drag: Option<Drag>,
    pub selected: Option<AnnotationId>,
    pub text: Option<TextEdit>,
    pub strip: Option<LineStrip>,
    /// The region, overlay-local: magnifier views and marks stay on it.
    pub region: Rect,
    /// The selected annotation as it was before the arrows moved it (one undo step).
    nudged: Option<Annotation>,
    /// Ctrl+Shift+C's copy and how many times it was pasted since.
    copied: Option<(Annotation, i32)>,
}

impl Editor {
    pub fn new(defaults: ToolDefaults) -> Editor {
        Editor {
            doc: Doc {
                list: Vec::new(),
                numbers: NumberSequence::START,
            },
            history: EditHistory::new(),
            tool: ToolKind::None,
            defaults,
            drag: None,
            selected: None,
            text: None,
            strip: None,
            region: Rect::EMPTY,
            nudged: None,
            copied: None,
        }
    }

    /// Ink, shapes, anything: what discarding the region would lose.
    pub fn has_annotations(&self) -> bool {
        !self.doc.list.is_empty()
    }

    /// The topmost annotation under `p` that a press with the current tool picks up: the
    /// number tool only picks up number markers and numbers what lies under the others.
    pub fn grabbable_at(&self, p: Point) -> Option<&Annotation> {
        self.doc.list.iter().rev().find(|a| {
            hits(a, p)
                && number_marker::press_grabs(
                    self.tool,
                    matches!(a.kind, AnnotationKind::Number { .. }),
                )
        })
    }

    /// The topmost annotation under `p`, whatever the tool.
    pub fn annotation_at(&self, p: Point) -> Option<&Annotation> {
        self.doc.list.iter().rev().find(|a| hits(a, p))
    }

    pub fn selected_annotation(&self) -> Option<&Annotation> {
        self.selected.and_then(|id| self.doc.get(id))
    }

    /// Select `id`: its box, and its options on the toolbar.
    pub fn select(&mut self, id: AnnotationId) {
        if self.selected != Some(id) {
            self.commit_nudge();
            self.history.seal();
        }
        self.selected = Some(id);
    }

    /// Clear the selection (the tool's options again).
    pub fn deselect(&mut self) {
        if self.selected.take().is_some() {
            self.commit_nudge();
            self.history.seal();
        }
    }

    /// Pick `kind`: text being typed is finished (unless it is the text tool again), an open
    /// strip too, and another tool starts something new, so the selection goes.
    pub fn select_tool(&mut self, kind: ToolKind) {
        if kind != ToolKind::Text {
            self.commit_text();
        }
        self.finish_strip();
        if kind != self.tool {
            self.deselect();
        }
        self.tool = kind;
    }

    // ------------------------------------------------------------- history ---

    /// Add `a` on top of its layer, as one undo step.
    pub fn add(&mut self, a: Annotation) -> AnnotationId {
        let index = self.doc.top_of_layer(&a);
        self.insert_recorded(index, a)
    }

    /// Insert `a` at `index` and record it.
    fn insert_recorded(&mut self, index: usize, a: Annotation) -> AnnotationId {
        let index = index.min(self.doc.list.len());
        let id = a.id;
        self.doc.list.insert(index, a.clone());
        self.history.push(
            move |doc: &mut Doc| doc.list.retain(|x| x.id != id),
            move |doc: &mut Doc| doc.restore(index, &a),
        );
        id
    }

    /// Record that annotation `before.id` became `after` (already applied), as one step.
    pub fn record_change(&mut self, before: Annotation, after: Annotation) {
        if before == after {
            return;
        }
        self.history.push(
            move |doc: &mut Doc| doc.replace(before.clone()),
            move |doc: &mut Doc| doc.replace(after.clone()),
        );
    }

    /// Apply `after` in place of the annotation with its id and record it as a restyle,
    /// joined to the one before while the same drag, key or run of wheel notches goes on.
    pub fn restyle(&mut self, after: Annotation) {
        let Some(before) = self.doc.get(after.id).cloned() else {
            return;
        };
        if before == after {
            return;
        }
        self.doc.replace(after.clone());
        let key = MergeKey {
            target: after.id.value(),
            property: "style",
        };
        self.history.push_or_merge(
            key,
            move |doc: &mut Doc| doc.replace(before.clone()),
            move |doc: &mut Doc| doc.replace(after.clone()),
        );
    }

    /// Record annotations already removed, each with its old index, as one undo step; undo
    /// re-inserts in reverse order, so each lands back where it was.
    fn record_removal(&mut self, removed: Vec<(usize, Annotation)>) {
        if removed.is_empty() {
            return;
        }
        let ids: Vec<AnnotationId> = removed.iter().map(|(_, a)| a.id).collect();
        self.history.push(
            move |doc: &mut Doc| {
                for (i, a) in removed.iter().rev() {
                    doc.restore(*i, a);
                }
            },
            move |doc: &mut Doc| doc.list.retain(|a| !ids.contains(&a.id)),
        );
    }

    /// Delete the selected annotation.
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected.take() else {
            return false;
        };
        self.nudged = None;
        let Some(i) = self.doc.index_of(id) else {
            return false;
        };
        let a = self.doc.list.remove(i);
        self.record_removal(vec![(i, a)]);
        true
    }

    /// Ctrl+Shift+Z (or the eraser's right-click outside the region): remove everything as
    /// one undo step; the number markers start again from 1.
    pub fn clear_all(&mut self) {
        self.commit_text();
        self.finish_strip();
        if !self.has_annotations() {
            return;
        }
        self.deselect();
        let removed: Vec<Annotation> = std::mem::take(&mut self.doc.list);
        let numbers = self.doc.numbers;
        self.doc.numbers = NumberSequence::START;
        self.history.push(
            move |doc: &mut Doc| {
                doc.list = removed.clone();
                doc.numbers = numbers;
            },
            |doc: &mut Doc| {
                doc.list.clear();
                doc.numbers = NumberSequence::START;
            },
        );
    }

    pub fn undo(&mut self) {
        self.commit_text();
        self.finish_strip();
        self.commit_nudge();
        self.history.undo(&mut self.doc);
        self.forget_missing_selection();
    }

    pub fn redo(&mut self) {
        self.commit_text();
        self.finish_strip();
        self.commit_nudge();
        self.history.redo(&mut self.doc);
        self.forget_missing_selection();
    }

    fn forget_missing_selection(&mut self) {
        if let Some(id) = self.selected {
            if self.doc.index_of(id).is_none() {
                self.selected = None;
            }
        }
    }

    /// Back to framing: everything goes, with its history.
    pub fn reset(&mut self) {
        self.text = None;
        self.strip = None;
        self.drag = None;
        self.selected = None;
        self.nudged = None;
        self.doc.list.clear();
        self.doc.numbers = NumberSequence::START;
        self.history.clear();
    }

    // ------------------------------------------------------------- numbers ---

    /// A click with the number tool: the next number's marker centred on `at`. One undo step,
    /// which also gives the number back.
    pub fn place_number(&mut self, at: Point) {
        let number = self.doc.numbers.next();
        let spec = screenpaste_core::editor::annotation::NumberMarkerSpec {
            number,
            diameter: self.defaults.number_size,
            fill: self.defaults.shape_color,
        };
        let marker = number_marker::create(spec, at);
        let index = self.doc.top_of_layer(&marker);
        let id = marker.id;
        self.doc.list.insert(index, marker.clone());
        self.doc.numbers = self.doc.numbers.after_placing();
        self.history.push(
            move |doc: &mut Doc| {
                doc.list.retain(|x| x.id != id);
                doc.numbers = doc.numbers.after_undoing(number);
            },
            move |doc: &mut Doc| {
                doc.restore(index, &marker);
                doc.numbers = doc.numbers.after_redoing(number);
            },
        );
    }

    /// + / -: the number the next click places.
    pub fn step_next_number(&mut self, delta: i32) -> i32 {
        self.doc.numbers = self.doc.numbers.adjusted(delta);
        self.doc.numbers.next()
    }

    // --------------------------------------------------------------- nudges ---

    /// An arrow with an annotation selected: move it by (`dx`, `dy`). The presses of a held
    /// arrow become one undo step ([`Editor::commit_nudge`]).
    pub fn nudge_selected(&mut self, dx: f64, dy: f64) {
        let Some(a) = self.selected_annotation().cloned() else {
            return;
        };
        if self.nudged.as_ref().is_none_or(|n| n.id != a.id) {
            self.commit_nudge();
            self.nudged = Some(a.clone());
        }
        self.doc.replace(a.translated(Vector::new(dx, dy)));
    }

    /// Record the arrows' moves since the first press, if any.
    pub fn commit_nudge(&mut self) {
        let Some(before) = self.nudged.take() else {
            return;
        };
        if let Some(after) = self.doc.get(before.id).cloned() {
            if moved_enough(&before, &after) {
                self.record_change(before, after);
            }
        }
    }

    /// The region (overlay-local): magnifier views and marks stay on it.
    pub fn set_region(&mut self, region: Rect) {
        self.region = region;
    }
}

/// Whether two boxes differ by at least half a pixel anywhere.
fn differs(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() >= MIN_MOVE
        || (a.y - b.y).abs() >= MIN_MOVE
        || (a.width - b.width).abs() >= MIN_MOVE
        || (a.height - b.height).abs() >= MIN_MOVE
}

/// Whether `after` moved at least half a pixel from `before` (a magnifier's framed source
/// counts: moving it re-points the view).
pub(super) fn moved_enough(before: &Annotation, after: &Annotation) -> bool {
    if differs(before.bounds(), after.bounds()) {
        return true;
    }
    match (&before.kind, &after.kind) {
        (AnnotationKind::Magnify { spec: b, .. }, AnnotationKind::Magnify { spec: a, .. }) => {
            differs(b.source, a.source)
        }
        (AnnotationKind::Line { points: b, .. }, AnnotationKind::Line { points: a, .. }) => b != a,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
