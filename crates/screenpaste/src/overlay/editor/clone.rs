//! Duplicating annotations (C# `CaptureOverlayWindow.Clone.cs`): Ctrl+Shift+C copies the
//! selected annotation and Ctrl+Shift+V pastes a copy of it, each paste 10 px further on, on
//! top of its layer and selected; Ctrl+drag (draw.rs) drags a copy off one. Each copy is one
//! undo step. A right-click with a fill tool marks an area: a shape or blur over it, or the
//! eraser clears it.

use screenpaste_core::editor::annotation_cloner;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Rect, Vector};

use super::Editor;

/// How far each paste lands further on.
const PASTE_STEP: f64 = 10.0;

impl Editor {
    /// Ctrl+Shift+C: remember a copy of the selected annotation as it is now. False with
    /// nothing selected.
    pub fn copy_selected(&mut self) -> bool {
        let Some(a) = self.selected_annotation() else {
            return false;
        };
        self.copied = Some((annotation_cloner::clone(a, Vector::new(0.0, 0.0)), 0));
        true
    }

    /// Ctrl+Shift+V: a copy of the copied annotation, a step further on each time.
    pub fn paste_copied(&mut self) {
        let Some((template, count)) = self.copied.take() else {
            return;
        };
        let step = PASTE_STEP * f64::from(count + 1);
        let copy = annotation_cloner::clone(&template, Vector::new(step, step));
        self.copied = Some((template, count + 1));
        let id = self.add(copy);
        self.select(id);
    }

    /// A fill tool's mark over `area` (overlay-local), one undo step: a shape in the shape
    /// tool's style, a blur, or the eraser clearing it.
    pub fn mark_area(&mut self, area: Rect) {
        match self.tool {
            ToolKind::Shape => {
                let shape = self.new_shape(area);
                self.add(shape);
            }
            ToolKind::Blur => {
                let blur = self.new_blur(area);
                self.add(blur);
            }
            ToolKind::Eraser => self.erase_within(area),
            _ => {}
        }
    }

    /// A right-click outside the region with a fill tool: mark all of it (the eraser clears
    /// everything).
    pub fn mark_whole_area(&mut self) {
        if self.tool == ToolKind::Eraser {
            self.clear_all();
        } else {
            self.mark_area(self.region);
        }
    }
}
