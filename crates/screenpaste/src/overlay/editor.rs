//! The annotating half of a capture: the annotations, their undo history, the current tool
//! with its look (from the tool defaults), and what a press, drag and release with that tool
//! make (C# `CaptureOverlayWindow.Tools.cs`, `.Number.cs`, `.Eraser.cs`, `.History.cs`).
//!
//! Every coordinate is the capture's (overlay-local physical px, indexing the screenshot);
//! the region only clips where drawing starts.

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::{
    Annotation, AnnotationId, AnnotationKind, BlurSpec, LineStyle, MagnifySpec, NumberMarkerSpec,
    ShapeStyle, StrokeStyle, TextStyle,
};
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::edit_history::EditHistory;
use screenpaste_core::editor::number_marker;
use screenpaste_core::editor::number_sequence::NumberSequence;
use screenpaste_core::editor::shape_constraints;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect, Size, Vector};
use screenpaste_core::rendering::magnify_geometry;

use crate::gfx::paint::{Font, measure_text};

/// Under this a drawn shape, blur or magnifier is a stray click and is dropped.
const MIN_DRAWN_SIDE: f64 = 3.0;
/// How far from a thin annotation's line a press still picks it up.
const PICK_SLOP: f64 = 4.0;

/// The annotation list the history's commands act on.
pub(super) type Doc = Vec<Annotation>;

/// What the pointer is doing while the left button is down.
pub(super) enum Drag {
    /// Framing a new shape, line, blur or magnifier from `start`.
    Frame { start: Point, current: Point },
    /// Inking a marker or highlighter stroke.
    Ink { points: Vec<Point> },
    /// Moving annotation `id`, picked up at `grab`, as it was before.
    Move {
        id: AnnotationId,
        grab: Point,
        before: Annotation,
    },
    /// Erasing: what this drag removed so far, with each one's index.
    Erase { removed: Vec<(usize, Annotation)> },
}

/// Text being typed, committed as a text annotation when done.
pub(super) struct TextEdit {
    pub origin: Point,
    pub text: String,
    /// The annotation being typed again (double-click), replaced on commit.
    pub replacing: Option<(usize, Annotation)>,
}

pub(super) struct Editor {
    pub annotations: Doc,
    pub history: EditHistory<Doc>,
    pub tool: ToolKind,
    /// The tools' current look; written back to the settings when the capture ends.
    pub defaults: ToolDefaults,
    pub numbers: NumberSequence,
    pub drag: Option<Drag>,
    pub selected: Option<AnnotationId>,
    pub text: Option<TextEdit>,
}

/// Find an annotation by id.
pub(super) fn index_of(doc: &Doc, id: AnnotationId) -> Option<usize> {
    doc.iter().position(|a| a.id == id)
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 == 0.0 {
        return p.distance_to(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance_to(a + ab * t)
}

fn near_polyline(points: &[Point], p: Point, reach: f64) -> bool {
    match points {
        [] => false,
        [only] => p.distance_to(*only) <= reach,
        _ => points
            .windows(2)
            .any(|w| segment_distance(p, w[0], w[1]) <= reach),
    }
}

/// Whether a press at `p` lands on `a`: thin things (ink, lines, outlines) near their line,
/// filled things anywhere inside.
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

impl Editor {
    pub fn new(defaults: ToolDefaults) -> Editor {
        Editor {
            annotations: Vec::new(),
            history: EditHistory::new(),
            tool: ToolKind::None,
            defaults,
            numbers: NumberSequence::new(1),
            drag: None,
            selected: None,
            text: None,
        }
    }

    pub fn has_annotations(&self) -> bool {
        !self.annotations.is_empty()
    }

    /// The topmost annotation under `p`.
    pub fn annotation_at(&self, p: Point) -> Option<&Annotation> {
        self.annotations.iter().rev().find(|a| hits(a, p))
    }

    // ------------------------------------------------------------- history ---

    /// Add `a` on top, as one undo step.
    pub fn add(&mut self, a: Annotation) {
        let index = self.annotations.len();
        self.annotations.push(a.clone());
        let id = a.id;
        self.history.push(
            move |doc: &mut Doc| doc.retain(|x| x.id != id),
            move |doc: &mut Doc| doc.insert(index.min(doc.len()), a.clone()),
        );
    }

    /// Replace annotation `before.id` with `after` (already applied), as one undo step.
    pub fn record_change(&mut self, before: Annotation, after: Annotation) {
        if before == after {
            return;
        }
        self.history.push(
            move |doc: &mut Doc| {
                if let Some(i) = index_of(doc, before.id) {
                    doc[i] = before.clone();
                }
            },
            move |doc: &mut Doc| {
                if let Some(i) = index_of(doc, after.id) {
                    doc[i] = after.clone();
                }
            },
        );
    }

    /// Remove annotations (already removed), each at its old index, as one undo step.
    fn record_removal(&mut self, removed: Vec<(usize, Annotation)>) {
        if removed.is_empty() {
            return;
        }
        let ids: Vec<AnnotationId> = removed.iter().map(|(_, a)| a.id).collect();
        self.history.push(
            move |doc: &mut Doc| {
                // Back in reverse removal order, so each lands at its old index.
                for (i, a) in removed.iter().rev() {
                    doc.insert((*i).min(doc.len()), a.clone());
                }
            },
            move |doc: &mut Doc| doc.retain(|a| !ids.contains(&a.id)),
        );
    }

    /// Delete the selected annotation.
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected.take() else {
            return false;
        };
        let Some(i) = index_of(&self.annotations, id) else {
            return false;
        };
        let a = self.annotations.remove(i);
        self.record_removal(vec![(i, a)]);
        true
    }

    /// Remove every annotation (Ctrl+Shift+Z), undoable.
    pub fn clear_all(&mut self) {
        let removed: Vec<(usize, Annotation)> = self.annotations.drain(..).enumerate().collect();
        // record_removal re-inserts in reverse order, so keep indices ascending
        self.selected = None;
        self.record_removal(removed);
    }

    pub fn undo(&mut self) {
        self.commit_text();
        self.history.undo(&mut self.annotations);
        self.forget_missing_selection();
    }

    pub fn redo(&mut self) {
        self.commit_text();
        self.history.redo(&mut self.annotations);
        self.forget_missing_selection();
    }

    fn forget_missing_selection(&mut self) {
        if let Some(id) = self.selected {
            if index_of(&self.annotations, id).is_none() {
                self.selected = None;
            }
        }
    }

    // --------------------------------------------------------------- looks ---

    fn stroke_style(&self, highlighter: bool) -> StrokeStyle {
        let d = &self.defaults;
        let (color, width, opacity) = if highlighter {
            (
                d.highlighter_color,
                d.highlighter_width,
                d.highlighter_opacity,
            )
        } else {
            (d.pen_color, d.pen_width, d.pen_opacity)
        };
        StrokeStyle {
            color: color.with_opacity(opacity),
            width,
            highlighter,
        }
    }

    fn shape_style(&self) -> ShapeStyle {
        let d = &self.defaults;
        ShapeStyle {
            kind: d.shape_kind,
            filled: d.shape_filled,
            color: d.shape_color,
            width: d.shape_width,
        }
    }

    fn line_style(&self) -> LineStyle {
        let d = &self.defaults;
        LineStyle {
            color: d.line_color,
            width: d.line_width,
            arrow_start: d.line_arrow_start,
            arrow_end: d.line_arrow_end,
        }
    }

    pub fn text_style(&self) -> TextStyle {
        let d = &self.defaults;
        TextStyle {
            font: d.text_font.clone(),
            size: d.text_size,
            color: d.text_color,
            bold: d.text_bold,
            italic: d.text_italic,
            strikethrough: d.text_strikethrough,
        }
    }

    fn blur_spec(&self) -> BlurSpec {
        let d = &self.defaults;
        let strength = match d.blur_kind {
            screenpaste_core::editor::tool_kind::BlurKind::Gaussian => d.gaussian_strength,
            screenpaste_core::editor::tool_kind::BlurKind::Mosaic => d.mosaic_strength,
        };
        BlurSpec {
            kind: d.blur_kind,
            strength,
        }
    }

    fn magnify_spec(&self, source: Rect) -> MagnifySpec {
        let d = &self.defaults;
        MagnifySpec {
            source,
            shape: d.magnify_shape,
            zoom: d.magnify_zoom,
            border_thickness: d.magnify_border_width,
            border_color: d.magnify_border_color,
            connector: d.magnify_connector,
            shadow: d.magnify_shadow,
            smooth: d.magnify_smooth,
            include_annotations: d.magnify_include_annotations,
        }
    }

    // -------------------------------------------------------------- pointer ---

    /// A left press at `p` inside the region. `square` is Shift (square shapes, straight
    /// ink, 45° lines).
    pub fn press(&mut self, p: Point, _square: bool) {
        self.commit_text();
        // A press on an annotation picks it up (the number tool only grabs its own markers).
        if self.tool != ToolKind::Eraser {
            if let Some(a) = self.annotation_at(p).cloned() {
                let on_marker = matches!(a.kind, AnnotationKind::Number { .. });
                if number_marker::press_grabs(self.tool, on_marker) {
                    self.selected = Some(a.id);
                    self.drag = Some(Drag::Move {
                        id: a.id,
                        grab: p,
                        before: a,
                    });
                    return;
                }
            }
        }
        self.selected = None;
        self.drag = match self.tool {
            ToolKind::None | ToolKind::Sticker => None,
            ToolKind::MarkerPen | ToolKind::Highlighter => Some(Drag::Ink { points: vec![p] }),
            ToolKind::Shape | ToolKind::Line | ToolKind::Blur | ToolKind::Magnify => {
                Some(Drag::Frame {
                    start: p,
                    current: p,
                })
            }
            ToolKind::Eraser => {
                let mut drag = Drag::Erase {
                    removed: Vec::new(),
                };
                self.erase_at(&mut drag, p);
                Some(drag)
            }
            ToolKind::Number => {
                let spec = NumberMarkerSpec {
                    number: self.numbers.next(),
                    diameter: self.defaults.number_size,
                    fill: self.defaults.shape_color,
                };
                self.add(number_marker::create(spec, p));
                self.numbers = self.numbers.after_placing();
                None
            }
            ToolKind::Text => {
                self.text = Some(TextEdit {
                    origin: p,
                    text: String::new(),
                    replacing: None,
                });
                None
            }
        };
    }

    /// The pointer moved to `p` with the button down.
    pub fn drag_to(&mut self, p: Point, square: bool) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        match &mut drag {
            Drag::Frame { current, .. } => *current = p,
            Drag::Ink { points } => {
                if square && !points.is_empty() {
                    // Shift: a straight stroke from where it started.
                    points.truncate(1);
                }
                points.push(p);
            }
            Drag::Move { id, grab, before } => {
                let moved = before.translated(p - *grab);
                if let Some(i) = index_of(&self.annotations, *id) {
                    self.annotations[i] = moved;
                }
            }
            Drag::Erase { .. } => self.erase_at(&mut drag, p),
        }
        self.drag = Some(drag);
    }

    /// The button was released at `p`.
    pub fn release(&mut self, p: Point, square: bool) {
        let Some(drag) = self.drag.take() else { return };
        match drag {
            Drag::Frame { start, .. } => {
                if let Some(a) = self.framed(start, p, square) {
                    self.add(a);
                }
            }
            Drag::Ink { mut points } => {
                if square && points.len() > 1 {
                    let last = p;
                    points.truncate(1);
                    points.push(last);
                }
                let highlighter = self.tool == ToolKind::Highlighter;
                self.add(Annotation::new(AnnotationKind::Stroke {
                    points,
                    style: self.stroke_style(highlighter),
                }));
            }
            Drag::Move { id, before, .. } => {
                if let Some(i) = index_of(&self.annotations, id) {
                    let after = self.annotations[i].clone();
                    self.record_change(before, after);
                }
            }
            Drag::Erase { removed } => self.record_removal(removed),
        }
    }

    /// The annotation a framing drag from `start` to `end` makes, or `None` for a stray click.
    fn framed(&self, start: Point, end: Point, square: bool) -> Option<Annotation> {
        let frame = shape_constraints::frame(start, end, square);
        let big_enough = frame.width >= MIN_DRAWN_SIDE || frame.height >= MIN_DRAWN_SIDE;
        match self.tool {
            ToolKind::Shape if big_enough => Some(Annotation::new(AnnotationKind::Shape {
                frame,
                style: self.shape_style(),
            })),
            ToolKind::Line if start.distance_to(end) >= MIN_DRAWN_SIDE => {
                let end = if square {
                    arrow_geometry::snap_to_45(start, end)
                } else {
                    end
                };
                Some(Annotation::new(AnnotationKind::Line {
                    points: vec![start, end],
                    style: self.line_style(),
                }))
            }
            ToolKind::Blur if frame.width >= MIN_DRAWN_SIDE && frame.height >= MIN_DRAWN_SIDE => {
                Some(Annotation::new(AnnotationKind::Blur {
                    frame,
                    spec: self.blur_spec(),
                }))
            }
            ToolKind::Magnify
                if frame.width >= MIN_DRAWN_SIDE && frame.height >= MIN_DRAWN_SIDE =>
            {
                let spec = self.magnify_spec(frame);
                // `place` needs the region; the caller passes it through `place_magnifier`.
                Some(Annotation::new(AnnotationKind::Magnify {
                    view_origin: frame.top_left(),
                    spec,
                }))
            }
            _ => None,
        }
    }

    /// Put a just-framed magnifier's view next to its source inside `region`.
    pub fn place_new_magnifier(&mut self, region: Rect) {
        if let Some(Annotation {
            kind: AnnotationKind::Magnify { view_origin, spec },
            ..
        }) = self.annotations.last_mut()
        {
            if *view_origin == spec.source.top_left() {
                *view_origin = magnify_geometry::place(spec, region);
            }
        }
    }

    /// The annotation a framing drag would make right now, for the live preview.
    pub fn preview(&self, square: bool) -> Option<Annotation> {
        match &self.drag {
            Some(Drag::Frame { start, current }) => self.framed(*start, *current, square),
            Some(Drag::Ink { points }) => Some(Annotation::new(AnnotationKind::Stroke {
                points: points.clone(),
                style: self.stroke_style(self.tool == ToolKind::Highlighter),
            })),
            _ => None,
        }
    }

    /// Remove every annotation the eraser at `p` touches.
    fn erase_at(&mut self, drag: &mut Drag, p: Point) {
        let Drag::Erase { removed } = drag else {
            return;
        };
        let r = self.defaults.eraser_width / 2.0;
        while let Some(i) = self.annotations.iter().rposition(|a| {
            hits(a, p) || hits(a, p + Vector::new(r, 0.0)) || hits(a, p - Vector::new(r, 0.0))
        }) {
            let a = self.annotations.remove(i);
            removed.push((i, a));
        }
    }

    // ----------------------------------------------------------------- text ---

    pub fn type_char(&mut self, c: char) {
        if let Some(t) = &mut self.text {
            match c {
                '\u{8}' => {
                    t.text.pop();
                }
                '\r' => t.text.push('\n'),
                c if !c.is_control() => t.text.push(c),
                _ => {}
            }
        }
    }

    /// The text being typed as an annotation (its size measured), if any is typed.
    pub fn text_preview(&self) -> Option<Annotation> {
        let t = self.text.as_ref()?;
        let style = self.text_style();
        let font = Font {
            family: &style.font,
            size: style.size,
            bold: style.bold,
            italic: style.italic,
            strikethrough: style.strikethrough,
        };
        let shown = if t.text.is_empty() { " " } else { &t.text };
        let size = measure_text(shown, &font);
        Some(Annotation::new(AnnotationKind::Text {
            origin: t.origin,
            text: t.text.clone(),
            style,
            size: Size::new(size.width.max(2.0), size.height),
        }))
    }

    /// Finish the text being typed: an annotation when anything was typed.
    pub fn commit_text(&mut self) {
        let Some(preview) = self.text_preview() else {
            return;
        };
        let edit = self.text.take();
        let typed =
            matches!(&preview.kind, AnnotationKind::Text { text, .. } if !text.trim().is_empty());
        if let Some((index, old)) = edit.and_then(|e| e.replacing) {
            if typed {
                let after = Annotation {
                    id: old.id,
                    kind: preview.kind,
                };
                self.annotations
                    .insert(index.min(self.annotations.len()), after.clone());
                self.record_change(old, after);
            } else {
                self.record_removal(vec![(index, old)]);
            }
            return;
        }
        if typed {
            self.add(preview);
        }
    }

    pub fn cancel_text(&mut self) {
        if let Some(TextEdit {
            replacing: Some((index, old)),
            ..
        }) = self.text.take()
        {
            self.annotations
                .insert(index.min(self.annotations.len()), old);
        }
    }

    /// The colour new annotations of the current tool get, for the toolbar's swatch.
    pub fn tool_color(&self) -> Option<Color> {
        let d = &self.defaults;
        match self.tool {
            ToolKind::MarkerPen => Some(d.pen_color),
            ToolKind::Highlighter => Some(d.highlighter_color),
            ToolKind::Text => Some(d.text_color),
            ToolKind::Shape | ToolKind::Number => Some(d.shape_color),
            ToolKind::Line => Some(d.line_color),
            ToolKind::Magnify => Some(d.magnify_border_color),
            _ => None,
        }
    }

    /// Give the current tool (and the selected annotation it edits) another colour.
    pub fn set_tool_color(&mut self, c: Color) {
        let d = &mut self.defaults;
        match self.tool {
            ToolKind::MarkerPen => d.pen_color = c,
            ToolKind::Highlighter => d.highlighter_color = c,
            ToolKind::Text => d.text_color = c,
            ToolKind::Shape | ToolKind::Number => d.shape_color = c,
            ToolKind::Line => d.line_color = c,
            ToolKind::Magnify => d.magnify_border_color = c,
            _ => {}
        }
    }

    /// Pick `tool`; picking the current one again drops it.
    pub fn select_tool(&mut self, tool: ToolKind) {
        self.commit_text();
        self.tool = if self.tool == tool {
            ToolKind::None
        } else {
            tool
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::editor::tool_kind::ShapeKind;
    use screenpaste_core::settings::app_settings::AppSettings;

    fn editor(tool: ToolKind) -> Editor {
        let mut e = Editor::new(ToolDefaults::from_settings(&AppSettings::default()));
        e.tool = tool;
        e
    }

    #[test]
    fn a_shape_drag_adds_one_undoable_shape() {
        let mut e = editor(ToolKind::Shape);
        e.press(Point::new(10.0, 10.0), false);
        e.drag_to(Point::new(50.0, 40.0), false);
        e.release(Point::new(50.0, 40.0), false);
        assert_eq!(e.annotations.len(), 1);
        assert_eq!(e.annotations[0].bounds(), Rect::new(10.0, 10.0, 40.0, 30.0));
        e.undo();
        assert!(e.annotations.is_empty());
        e.redo();
        assert_eq!(e.annotations.len(), 1);
    }

    #[test]
    fn a_click_with_a_frame_tool_draws_nothing() {
        let mut e = editor(ToolKind::Blur);
        e.press(Point::new(10.0, 10.0), false);
        e.release(Point::new(11.0, 11.0), false);
        assert!(e.annotations.is_empty());
    }

    #[test]
    fn pressing_an_annotation_moves_it_as_one_step() {
        let mut e = editor(ToolKind::Shape);
        e.add(Annotation::new(AnnotationKind::Shape {
            frame: Rect::new(0.0, 0.0, 20.0, 20.0),
            style: ShapeStyle {
                kind: ShapeKind::Rectangle,
                filled: true,
                color: Color::BLACK,
                width: 3.0,
            },
        }));
        e.press(Point::new(5.0, 5.0), false);
        e.drag_to(Point::new(15.0, 25.0), false);
        e.release(Point::new(15.0, 25.0), false);
        assert_eq!(e.annotations[0].bounds(), Rect::new(10.0, 20.0, 20.0, 20.0));
        e.undo();
        assert_eq!(e.annotations[0].bounds(), Rect::new(0.0, 0.0, 20.0, 20.0));
    }

    #[test]
    fn numbers_count_up() {
        let mut e = editor(ToolKind::Number);
        e.press(Point::new(10.0, 10.0), false);
        e.press(Point::new(100.0, 10.0), false);
        let numbers: Vec<i32> = e
            .annotations
            .iter()
            .filter_map(|a| match a.kind {
                AnnotationKind::Number { spec, .. } => Some(spec.number),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, vec![1, 2]);
    }

    #[test]
    fn the_eraser_removes_what_it_touches_and_undo_restores_the_order() {
        let mut e = editor(ToolKind::Eraser);
        for x in [0.0, 100.0] {
            e.add(Annotation::new(AnnotationKind::Stroke {
                points: vec![Point::new(x, 0.0), Point::new(x, 50.0)],
                style: StrokeStyle {
                    color: Color::BLACK,
                    width: 4.0,
                    highlighter: false,
                },
            }));
        }
        let ids: Vec<AnnotationId> = e.annotations.iter().map(|a| a.id).collect();
        e.press(Point::new(0.0, 20.0), false);
        e.release(Point::new(0.0, 20.0), false);
        assert_eq!(e.annotations.len(), 1);
        e.undo();
        assert_eq!(e.annotations.iter().map(|a| a.id).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn typed_text_becomes_an_annotation_and_empty_text_does_not() {
        let mut e = editor(ToolKind::Text);
        e.press(Point::new(5.0, 5.0), false);
        e.commit_text();
        assert!(e.annotations.is_empty());
        e.press(Point::new(5.0, 5.0), false);
        for c in "hi".chars() {
            e.type_char(c);
        }
        e.type_char('\u{8}');
        e.commit_text();
        assert!(matches!(&e.annotations[0].kind, AnnotationKind::Text { text, .. } if text == "h"));
    }

    #[test]
    fn clear_all_is_undoable() {
        let mut e = editor(ToolKind::Number);
        e.press(Point::new(1.0, 1.0), false);
        e.press(Point::new(50.0, 1.0), false);
        e.clear_all();
        assert!(e.annotations.is_empty());
        e.undo();
        assert_eq!(e.annotations.len(), 2);
    }
}
