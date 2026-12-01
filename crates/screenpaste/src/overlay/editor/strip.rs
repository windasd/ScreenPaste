//! The line tool's strip (C# `CaptureOverlayWindow.LineStrip.cs`): a click with the line
//! tool starts one, Snipaste-style. Each further click adds a point, the last segment follows
//! the pointer, and a right-click, Esc, Enter or a double-click finish it, as do switching
//! tools and exporting. Shift snaps each segment about its own start; the arrowheads sit at
//! the strip's two ends only.

use screenpaste_core::editor::annotation::{Annotation, AnnotationKind};
use screenpaste_core::editor::polyline_builder::PolylineBuilder;
use screenpaste_core::geom::Point;

use super::Editor;

/// The strip being clicked out, and where its last segment points.
pub(in crate::overlay) struct LineStrip {
    builder: PolylineBuilder,
    cursor: Point,
}

impl Editor {
    /// A click with the line tool at `first`; the pointer is at `cursor`.
    pub(super) fn start_strip(&mut self, first: Point, cursor: Point) {
        self.strip = Some(LineStrip {
            builder: PolylineBuilder::start(first),
            cursor,
        });
    }

    /// Another click: a point at `p`.
    pub fn strip_add(&mut self, p: Point, shift: bool) {
        if let Some(s) = &mut self.strip {
            s.builder = s.builder.add(p, shift);
            s.cursor = p;
        }
    }

    /// The pointer moved: the last segment follows it. False when no strip is open.
    pub fn strip_hover(&mut self, p: Point) -> bool {
        match &mut self.strip {
            Some(s) => {
                s.cursor = p;
                true
            }
            None => false,
        }
    }

    /// The open strip as it shows, in the line tool's current look.
    pub fn strip_preview(&self, shift: bool) -> Option<Annotation> {
        let s = self.strip.as_ref()?;
        let points = s.builder.preview(s.cursor, shift);
        (points.len() >= 2).then(|| {
            Annotation::new(AnnotationKind::Line {
                points,
                style: self.tool_line_style(),
            })
        })
    }

    /// End the open strip, if any: keep it as one undo step, or drop it when it is a single
    /// point or too small to see.
    pub fn finish_strip(&mut self) {
        let Some(s) = self.strip.take() else {
            return;
        };
        if let Some(points) = s.builder.finish() {
            let line = Annotation::new(AnnotationKind::Line {
                points: points.to_vec(),
                style: self.tool_line_style(),
            });
            self.add(line);
        }
    }
}
