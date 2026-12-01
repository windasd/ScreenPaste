//! The recording's annotations (C# `RecordingEditorWindow` annotation tools and direct
//! manipulation): text, rectangles and ellipses, lines and arrows, stickers, and Gaussian or
//! mosaic regions, authored in video pixels and static across the clip.
//!
//! Any annotation under the pointer is grabbed and moved whatever the tool; drawing only
//! starts on empty video. Blur regions sit above everything else, as C#'s `_blurHost` sat
//! over `_annoHost`: they are hit first and the export blurs the burnt-in annotations too.
//! Every change is one undo step.

use std::sync::Arc;

use screenpaste_core::editor::annotation::{
    Annotation, AnnotationId, AnnotationKind, BlurSpec, LineStyle, ShapeStyle, TextStyle,
};
use screenpaste_core::editor::arrow_geometry;
use screenpaste_core::editor::edit_history::{EditHistory, MergeKey};
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::BlurKind;
use screenpaste_core::geom::{Point, Rect, Size};
use screenpaste_core::image::BgraImage;
use screenpaste_core::recording::editor::{
    crop_region, drawn_region, sticker_frame, wheel_resized,
};
use screenpaste_core::recording::export::BlurRegion;

use crate::gfx::paint::{Font, measure_text};

/// A shape smaller than this either way is a stray click (C# 4 px).
const MIN_SHAPE_SIDE: f64 = 4.0;
/// A line shorter than this is a stray click (C# 8 px).
const MIN_LINE_LENGTH: f64 = 8.0;
/// A grab that moves less than this is a click, not a move (C# 0.5 px).
const MIN_MOVE: f64 = 0.5;

/// The editor's tools (C# `Tool`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    None,
    Text,
    Shape,
    Line,
    Blur,
    Mosaic,
    Sticker,
}

impl Tool {
    /// Whether a press on empty video draws something (C# `ToolNeedsInteract`).
    pub fn draws(self) -> bool {
        matches!(
            self,
            Tool::Text | Tool::Shape | Tool::Line | Tool::Blur | Tool::Mosaic
        )
    }
}

type Doc = Vec<Annotation>;

/// What the pointer is doing with the left button down over the video.
enum Drag {
    /// Drawing a shape, line or region from `start`.
    Draw { start: Point, current: Point },
    /// Moving annotation `id`, picked up at `grab`, as it was before.
    Move {
        id: AnnotationId,
        grab: Point,
        before: Annotation,
    },
}

/// Text being typed, committed as a text annotation when done.
struct TextEdit {
    origin: Point,
    text: String,
}

fn is_blur(a: &Annotation) -> bool {
    matches!(a.kind, AnnotationKind::Blur { .. })
}

fn index_of(doc: &Doc, id: AnnotationId) -> Option<usize> {
    doc.iter().position(|a| a.id == id)
}

/// How a font looks for measuring and drawing a text annotation.
pub(super) fn font_of(style: &TextStyle) -> Font<'_> {
    Font {
        family: &style.font,
        size: style.size,
        bold: style.bold,
        italic: style.italic,
        strikethrough: style.strikethrough,
    }
}

pub(super) struct Annotator {
    annotations: Doc,
    history: EditHistory<Doc>,
    pub tool: Tool,
    selected: Option<AnnotationId>,
    drag: Option<Drag>,
    text: Option<TextEdit>,
    /// Moves on with every change, so derived pictures (blur previews) know to refresh.
    revision: u64,
    /// The clip's size in px: the annotations' coordinate space.
    video: Size,
}

impl Annotator {
    pub fn new(video: Size) -> Annotator {
        Annotator {
            annotations: Vec::new(),
            history: EditHistory::new(),
            tool: Tool::None,
            selected: None,
            drag: None,
            text: None,
            revision: 0,
            video,
        }
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn is_typing(&self) -> bool {
        self.text.is_some()
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn has_selection(&self) -> bool {
        self.selected.is_some()
    }

    /// Everything but the blur regions, bottom first: the overlay burnt into the export.
    pub fn overlay(&self) -> impl Iterator<Item = &Annotation> {
        self.annotations.iter().filter(|a| !is_blur(a))
    }

    /// The blur regions, bottom first.
    pub fn blurs(&self) -> impl Iterator<Item = &Annotation> {
        self.annotations.iter().filter(|a| is_blur(a))
    }

    /// The blur regions as the export crops them (clamped to the frame; the ones moved off
    /// it are left out).
    pub fn blur_regions(&self) -> Vec<BlurRegion> {
        self.blurs()
            .filter_map(|a| match &a.kind {
                AnnotationKind::Blur { frame, spec } => {
                    crop_region(*frame, self.video).map(|rect| BlurRegion {
                        rect,
                        mosaic: spec.kind == BlurKind::Mosaic,
                        strength: spec.strength,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// The topmost annotation under `p`: blur regions first, as they lie on top.
    pub fn annotation_at(&self, p: Point) -> Option<&Annotation> {
        let on = |a: &&Annotation| a.bounds().contains(p);
        self.annotations
            .iter()
            .rev()
            .filter(|a| is_blur(a))
            .find(on)
            .or_else(|| {
                self.annotations
                    .iter()
                    .rev()
                    .filter(|a| !is_blur(a))
                    .find(on)
            })
    }

    /// The selected annotation's area (for the dashed selection box).
    pub fn selected_bounds(&self) -> Option<Rect> {
        let id = self.selected?;
        let i = index_of(&self.annotations, id)?;
        Some(self.annotations[i].bounds())
    }

    pub fn deselect(&mut self) {
        if self.selected.take().is_some() {
            self.touch();
        }
    }

    /// Pick `tool`; picking the current one again drops it (C# `SelectTool`).
    pub fn select_tool(&mut self, tool: Tool, d: &ToolDefaults) {
        self.commit_text(d);
        self.tool = if self.tool == tool { Tool::None } else { tool };
        self.touch();
    }

    // ------------------------------------------------------------- history ---

    fn add(&mut self, a: Annotation) {
        let index = self.annotations.len();
        self.annotations.push(a.clone());
        let id = a.id;
        self.history.push(
            move |doc: &mut Doc| doc.retain(|x| x.id != id),
            move |doc: &mut Doc| doc.insert(index.min(doc.len()), a.clone()),
        );
        self.touch();
    }

    /// `before` became `after` (already applied), as one undo step; consecutive changes
    /// under `merge` (wheel notches) are one step.
    fn record_change(
        &mut self,
        before: Annotation,
        after: Annotation,
        merge: Option<&'static str>,
    ) {
        if before == after {
            return;
        }
        let undo = move |doc: &mut Doc| {
            if let Some(i) = index_of(doc, before.id) {
                doc[i] = before.clone();
            }
        };
        let id = after.id;
        let redo = move |doc: &mut Doc| {
            if let Some(i) = index_of(doc, after.id) {
                doc[i] = after.clone();
            }
        };
        match merge {
            Some(property) => self.history.push_or_merge(
                MergeKey {
                    target: id.value(),
                    property,
                },
                undo,
                redo,
            ),
            None => self.history.push(undo, redo),
        }
        self.touch();
    }

    /// Delete the selected annotation (the Delete key).
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected.take() else {
            return false;
        };
        let Some(index) = index_of(&self.annotations, id) else {
            return false;
        };
        let removed = self.annotations.remove(index);
        self.history.push(
            move |doc: &mut Doc| {
                if index_of(doc, removed.id).is_none() {
                    doc.insert(index.min(doc.len()), removed.clone());
                }
            },
            move |doc: &mut Doc| doc.retain(|a| a.id != id),
        );
        self.touch();
        true
    }

    pub fn undo(&mut self, d: &ToolDefaults) {
        self.commit_text(d);
        self.history.undo(&mut self.annotations);
        self.after_history();
    }

    pub fn redo(&mut self, d: &ToolDefaults) {
        self.commit_text(d);
        self.history.redo(&mut self.annotations);
        self.after_history();
    }

    /// Undo or redo may have removed the selection.
    fn after_history(&mut self) {
        if let Some(id) = self.selected {
            if index_of(&self.annotations, id).is_none() {
                self.selected = None;
            }
        }
        self.touch();
    }

    // -------------------------------------------------------------- pointer ---

    /// A left press at `p` (video px) on the video.
    pub fn press(&mut self, p: Point, d: &ToolDefaults) {
        // A press inside the text being typed keeps typing; anywhere else commits it.
        if self
            .text_preview(d)
            .is_some_and(|t| t.bounds().inflate(4.0, 4.0).contains(p))
        {
            return;
        }
        self.commit_text(d);
        if let Some(a) = self.annotation_at(p).cloned() {
            self.selected = Some(a.id);
            self.drag = Some(Drag::Move {
                id: a.id,
                grab: p,
                before: a,
            });
            self.touch();
            return;
        }
        self.selected = None;
        match self.tool {
            Tool::Text => {
                self.text = Some(TextEdit {
                    origin: p,
                    text: String::new(),
                })
            }
            Tool::Shape | Tool::Line | Tool::Blur | Tool::Mosaic => {
                self.drag = Some(Drag::Draw {
                    start: p,
                    current: p,
                })
            }
            Tool::None | Tool::Sticker => {}
        }
        self.touch();
    }

    /// The pointer moved to `p` with the button down.
    pub fn drag_to(&mut self, p: Point) {
        match &mut self.drag {
            Some(Drag::Draw { current, .. }) => *current = p,
            Some(Drag::Move { id, grab, before }) => {
                let moved = before.translated(p - *grab);
                if let Some(i) = index_of(&self.annotations, *id) {
                    self.annotations[i] = moved;
                }
            }
            None => return,
        }
        self.touch();
    }

    /// The button was released at `p`; `shift` snaps a line to 45°.
    pub fn release(&mut self, p: Point, shift: bool, d: &ToolDefaults) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        match drag {
            Drag::Draw { start, .. } => {
                if let Some(a) = self.drawn(start, p, shift, d) {
                    self.add(a);
                }
            }
            Drag::Move { id, before, .. } => {
                let Some(i) = index_of(&self.annotations, id) else {
                    return;
                };
                let moved = before.bounds().top_left() - self.annotations[i].bounds().top_left();
                if moved.x.abs() < MIN_MOVE && moved.y.abs() < MIN_MOVE {
                    // A click, not a move: put it back exactly.
                    self.annotations[i] = before;
                } else {
                    let after = self.annotations[i].clone();
                    self.record_change(before, after, None);
                }
            }
        }
        self.touch();
    }

    /// The annotation a drag from `start` to `end` with the current tool makes, or `None`
    /// for a stray click.
    fn drawn(&self, start: Point, end: Point, shift: bool, d: &ToolDefaults) -> Option<Annotation> {
        let kind = match self.tool {
            Tool::Shape => {
                let frame = Rect::from_points(start, end);
                if frame.width < MIN_SHAPE_SIDE || frame.height < MIN_SHAPE_SIDE {
                    return None;
                }
                AnnotationKind::Shape {
                    frame,
                    style: ShapeStyle {
                        kind: d.shape_kind,
                        filled: d.shape_filled,
                        color: d.shape_color,
                        width: d.shape_width,
                    },
                }
            }
            Tool::Line => {
                let end = if shift {
                    arrow_geometry::snap_to_45(start, end)
                } else {
                    end
                };
                if start.distance_to(end) < MIN_LINE_LENGTH {
                    return None;
                }
                AnnotationKind::Line {
                    points: vec![start, end],
                    style: LineStyle {
                        color: d.line_color,
                        width: d.line_width,
                        arrow_start: d.line_arrow_start,
                        arrow_end: d.line_arrow_end,
                    },
                }
            }
            Tool::Blur | Tool::Mosaic => {
                let frame = drawn_region(start, end, self.video)?;
                let spec = if self.tool == Tool::Mosaic {
                    BlurSpec {
                        kind: BlurKind::Mosaic,
                        strength: d.mosaic_strength,
                    }
                } else {
                    BlurSpec {
                        kind: BlurKind::Gaussian,
                        strength: d.gaussian_strength,
                    }
                };
                AnnotationKind::Blur { frame, spec }
            }
            Tool::None | Tool::Text | Tool::Sticker => return None,
        };
        Some(Annotation::new(kind))
    }

    /// The shape or line being drawn, for the live preview.
    pub fn draw_preview(&self, shift: bool, d: &ToolDefaults) -> Option<Annotation> {
        match (&self.drag, self.tool) {
            (Some(Drag::Draw { start, current }), Tool::Shape | Tool::Line) => {
                self.drawn(*start, *current, shift, d)
            }
            _ => None,
        }
    }

    /// The region being dragged out with the blur or mosaic tool (C# dashed preview).
    pub fn region_preview(&self) -> Option<Rect> {
        match (&self.drag, self.tool) {
            (Some(Drag::Draw { start, current }), Tool::Blur | Tool::Mosaic) => {
                Some(Rect::from_points(*start, *current))
            }
            _ => None,
        }
    }

    /// Resize the sticker under `p` by one wheel notch; false when there is none.
    pub fn wheel(&mut self, p: Point, grow: bool) -> bool {
        let Some(i) = self.annotations.iter().rposition(|a| {
            matches!(a.kind, AnnotationKind::Sticker { .. }) && a.bounds().contains(p)
        }) else {
            return false;
        };
        let before = self.annotations[i].clone();
        let AnnotationKind::Sticker { frame, image } = &before.kind else {
            return false;
        };
        let after = Annotation {
            id: before.id,
            kind: AnnotationKind::Sticker {
                frame: wheel_resized(*frame, grow),
                image: image.clone(),
            },
        };
        self.annotations[i] = after.clone();
        self.record_change(before, after, Some("size"));
        true
    }

    // ----------------------------------------------------------------- text ---

    /// A typed character for the text being edited: Backspace deletes, Enter (which only
    /// arrives here with Shift held) breaks the line.
    pub fn type_char(&mut self, c: char) {
        let Some(t) = &mut self.text else {
            return;
        };
        match c {
            '\u{8}' => {
                t.text.pop();
            }
            '\r' => t.text.push('\n'),
            c if !c.is_control() => t.text.push(c),
            _ => return,
        }
        self.touch();
    }

    /// The text being typed as an annotation in the current text style (measured), if any.
    pub fn text_preview(&self, d: &ToolDefaults) -> Option<Annotation> {
        let t = self.text.as_ref()?;
        let style = TextStyle {
            font: d.text_font.clone(),
            size: d.text_size,
            color: d.text_color,
            bold: d.text_bold,
            italic: d.text_italic,
            strikethrough: d.text_strikethrough,
        };
        let shown = if t.text.is_empty() { " " } else { &t.text };
        let measured = measure_text(shown, &font_of(&style));
        Some(Annotation::new(AnnotationKind::Text {
            origin: t.origin,
            text: t.text.clone(),
            style,
            size: Size::new(measured.width.max(2.0), measured.height),
        }))
    }

    /// Finish the text being typed: an annotation when anything but blanks was typed
    /// (C# `CommitActiveText`).
    pub fn commit_text(&mut self, d: &ToolDefaults) {
        let Some(preview) = self.text_preview(d) else {
            return;
        };
        self.text = None;
        let typed =
            matches!(&preview.kind, AnnotationKind::Text { text, .. } if !text.trim().is_empty());
        if typed {
            self.add(preview);
        } else {
            self.touch();
        }
    }

    // ------------------------------------------------------------- stickers ---

    pub fn has_sticker(&self) -> bool {
        self.annotations
            .iter()
            .any(|a| matches!(a.kind, AnnotationKind::Sticker { .. }))
    }

    /// Add a chosen image, fitted and centred (C# `AddSticker`).
    pub fn add_sticker(&mut self, image: Arc<BgraImage>) {
        let size = Size::new(image.width() as f64, image.height() as f64);
        let frame = sticker_frame(size, self.video);
        self.add(Annotation::new(AnnotationKind::Sticker { frame, image }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::settings::app_settings::AppSettings;

    fn defaults() -> ToolDefaults {
        ToolDefaults::from_settings(&AppSettings::default())
    }

    fn annotator(tool: Tool) -> Annotator {
        let mut a = Annotator::new(Size::new(400.0, 300.0));
        a.tool = tool;
        a
    }

    fn drag(a: &mut Annotator, from: Point, to: Point, d: &ToolDefaults) {
        a.press(from, d);
        a.drag_to(to);
        a.release(to, false, d);
    }

    #[test]
    fn a_shape_drag_adds_one_undoable_shape() {
        let d = defaults();
        let mut a = annotator(Tool::Shape);
        drag(&mut a, Point::new(10.0, 10.0), Point::new(60.0, 40.0), &d);
        assert_eq!(a.overlay().count(), 1);
        a.undo(&d);
        assert_eq!(a.overlay().count(), 0);
        a.redo(&d);
        assert_eq!(a.overlay().count(), 1);
    }

    #[test]
    fn small_drags_draw_nothing() {
        let d = defaults();
        for tool in [Tool::Shape, Tool::Line, Tool::Blur, Tool::Mosaic] {
            let mut a = annotator(tool);
            drag(&mut a, Point::new(10.0, 10.0), Point::new(13.0, 13.0), &d);
            assert!(a.annotations.is_empty(), "{tool:?}");
        }
    }

    #[test]
    fn blur_regions_lie_on_top_and_export_clamped() {
        let d = defaults();
        let mut a = annotator(Tool::Shape);
        drag(&mut a, Point::new(0.0, 0.0), Point::new(100.0, 100.0), &d);
        a.select_tool(Tool::Mosaic, &d);
        drag(
            &mut a,
            Point::new(150.0, 150.0),
            Point::new(450.0, 350.0),
            &d,
        );
        // The region drawn past the frame was clipped to it.
        let regions = a.blur_regions();
        assert_eq!(regions.len(), 1);
        assert!(regions[0].mosaic);
        assert_eq!(regions[0].rect.right(), 400);
        // A press where both overlap grabs the blur region.
        a.select_tool(Tool::Shape, &d);
        drag(
            &mut a,
            Point::new(120.0, 120.0),
            Point::new(200.0, 200.0),
            &d,
        );
        let hit = a.annotation_at(Point::new(160.0, 160.0)).map(is_blur);
        assert_eq!(hit, Some(true));
    }

    #[test]
    fn grabbing_moves_whatever_the_tool_and_undo_puts_it_back() {
        let d = defaults();
        let mut a = annotator(Tool::Shape);
        drag(&mut a, Point::new(10.0, 10.0), Point::new(60.0, 40.0), &d);
        a.select_tool(Tool::Line, &d);
        drag(&mut a, Point::new(20.0, 20.0), Point::new(120.0, 70.0), &d);
        assert_eq!(a.annotations.len(), 1);
        assert_eq!(
            a.selected_bounds(),
            Some(Rect::new(110.0, 60.0, 50.0, 30.0))
        );
        a.undo(&d);
        assert_eq!(a.selected_bounds(), Some(Rect::new(10.0, 10.0, 50.0, 30.0)));
        // A click without moving changes nothing.
        let before = a.history.version();
        drag(&mut a, Point::new(20.0, 20.0), Point::new(20.2, 20.0), &d);
        assert_eq!(a.history.version(), before);
    }

    #[test]
    fn delete_removes_the_selection_undoably() {
        let d = defaults();
        let mut a = annotator(Tool::Shape);
        drag(&mut a, Point::new(10.0, 10.0), Point::new(60.0, 40.0), &d);
        assert!(!a.delete_selected());
        a.press(Point::new(30.0, 20.0), &d);
        a.release(Point::new(30.0, 20.0), false, &d);
        assert!(a.delete_selected());
        assert!(a.annotations.is_empty());
        a.undo(&d);
        assert_eq!(a.annotations.len(), 1);
    }

    #[test]
    fn typed_text_commits_and_blank_text_does_not() {
        let d = defaults();
        let mut a = annotator(Tool::Text);
        a.press(Point::new(5.0, 5.0), &d);
        a.type_char(' ');
        a.commit_text(&d);
        assert!(a.annotations.is_empty());
        a.press(Point::new(5.0, 5.0), &d);
        for c in "hi!".chars() {
            a.type_char(c);
        }
        a.type_char('\u{8}');
        a.type_char('\r');
        a.type_char('x');
        // Pressing elsewhere commits it.
        a.press(Point::new(300.0, 250.0), &d);
        assert!(matches!(
            &a.annotations[0].kind,
            AnnotationKind::Text { text, .. } if text == "hi\nx"
        ));
    }

    #[test]
    fn stickers_fit_and_the_wheel_resizes_them_in_one_step() {
        let d = defaults();
        let mut a = annotator(Tool::Sticker);
        assert!(!a.has_sticker());
        a.add_sticker(Arc::new(BgraImage::new(1000, 100)));
        assert!(a.has_sticker());
        let start = a.annotations[0].bounds();
        assert_eq!(start.width, 240.0);
        assert!(a.wheel(start.center(), true));
        assert!(a.wheel(start.center(), true));
        assert!(!a.wheel(Point::new(1.0, 1.0), true));
        assert!(a.annotations[0].bounds().width > 290.0);
        a.undo(&d);
        assert_eq!(a.annotations[0].bounds(), start);
    }

    #[test]
    fn picking_the_tool_again_drops_it() {
        let d = defaults();
        let mut a = annotator(Tool::None);
        a.select_tool(Tool::Blur, &d);
        assert_eq!(a.tool, Tool::Blur);
        a.select_tool(Tool::Blur, &d);
        assert_eq!(a.tool, Tool::None);
        assert!(Tool::Mosaic.draws() && !Tool::Sticker.draws());
    }
}
