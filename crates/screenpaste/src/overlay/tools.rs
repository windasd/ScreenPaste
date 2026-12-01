//! The annotation tools' keys and the wheel (C# `CaptureOverlayWindow.Tools.cs`): T / B / M /
//! E and Ctrl+0..9 pick a tool, Ctrl+Tab cycles through the toolbar, Tab flips the tool's
//! variant, and the wheel, 1 / 2 or [ / ] step its width (the font size for text). Shift+wheel
//! scales a selected rectangle or ellipse, the wheel re-zooms a selected magnifier, Alt+C
//! picks the colour under the cursor, + / - step the next number.

use screenpaste_core::capture::overlay_key_router::{
    OverlayCommand, OverlayKeyContext, OverlayRoute,
};
use screenpaste_core::editor::annotation::AnnotationKind;
use screenpaste_core::editor::annotation_frames;
use screenpaste_core::editor::shape_constraints;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::editor::tool_shortcuts;
use screenpaste_core::input::cursor_nudge;
use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::settings::loc;

use super::editor::MIN_SHAPE_SIZE;
use super::{Overlay, left_button_down};
use crate::win as platform;

/// One Shift+wheel notch on a selected shape.
const SHAPE_SCALE_STEP: f64 = 1.1;

impl Overlay {
    /// Execute an annotation tool command; false leaves the key unhandled.
    pub(super) fn run_tool_command(
        &mut self,
        route: OverlayRoute,
        ctx: &OverlayKeyContext,
    ) -> bool {
        use OverlayCommand as C;
        match route.command {
            C::MoveAnnotation => {
                let (dx, dy) = cursor_nudge::direction(ctx.key);
                self.editor.nudge_selected(f64::from(dx), f64::from(dy));
            }
            C::SelectTool => {
                if let Some(tool) = route.action.and_then(|a| a.tool) {
                    self.switch_tool(tool);
                }
            }
            C::NextTool => self.switch_tool(tool_shortcuts::cycle(
                &tool_shortcuts::CYCLE_ORDER,
                self.editor.tool,
                1,
            )),
            C::PreviousTool => self.switch_tool(tool_shortcuts::cycle(
                &tool_shortcuts::CYCLE_ORDER,
                self.editor.tool,
                -1,
            )),
            C::ToggleToolVariant => {
                if !ctx.is_repeat {
                    self.editor.toggle_variant(); // a held Tab must not make it flicker
                }
            }
            C::PenSizeDown => self.step_pen_size(-1),
            C::PenSizeUp => self.step_pen_size(1),
            C::PickColor => self.pick_screen_color(),
            C::ClearAll => self.editor.clear_all(),
            C::NumberDown => self.step_next_number(-1),
            C::NumberUp => self.step_next_number(1),
            C::CopyAnnotation => {
                if self.editor.copy_selected() {
                    self.flash_size_note(loc::t("annot.copied"));
                }
            }
            C::PasteAnnotation => self.editor.paste_copied(),
            C::FinishLineStrip => self.editor.finish_strip(),
            _ => return false,
        }
        true
    }

    /// A tool key or button: pick the tool, unless it is already active. The sticker tool
    /// asks for an image when there is none yet.
    pub(super) fn switch_tool(&mut self, tool: ToolKind) {
        if tool == self.editor.tool {
            return;
        }
        self.editor.select_tool(tool);
        if tool == ToolKind::Sticker
            && !self
                .editor
                .doc
                .list
                .iter()
                .any(|a| matches!(a.kind, AnnotationKind::Sticker { .. }))
        {
            self.add_sticker();
        }
    }

    /// The wheel, 1 / 2 or [ / ]: one step thinner or thicker; the size chip says the new
    /// value, since the toolbar may be hidden.
    pub(super) fn step_pen_size(&mut self, direction: i32) {
        if let Some(note) = self.editor.step_width(direction) {
            self.flash_size_note(format!("{} {:.0}", loc::t(note.label_key), note.value));
        }
    }

    /// + / -: the number the next click places.
    fn step_next_number(&mut self, delta: i32) {
        let next = self.editor.step_next_number(delta);
        self.flash_size_note(format!("{} {next}", loc::t("number.next")));
    }

    /// The wheel while editing (outside the toolbar).
    pub(super) fn on_editing_wheel(&mut self, direction: i32) {
        if self
            .editor
            .text
            .as_ref()
            .is_some_and(|t| t.contains(self.cursor))
        {
            if platform::modifiers() == ModifierKeys::NONE {
                self.step_pen_size(direction); // the font size of the text being typed
            }
            return;
        }
        if self.editor.wheel_selected_magnifier(direction) {
            return;
        }
        let modifiers = platform::modifiers();
        if modifiers == ModifierKeys::SHIFT {
            self.scale_selected_shape(direction);
            return;
        }
        if modifiers != ModifierKeys::NONE || left_button_down() {
            return;
        }
        if self.editor.tool == ToolKind::Sticker && self.scale_sticker_under_cursor(direction) {
            return;
        }
        self.step_pen_size(direction);
    }

    /// Shift+wheel on a selected rectangle or ellipse: scale it about its centre, one undo
    /// step per notch.
    fn scale_selected_shape(&mut self, direction: i32) {
        let Some(a) = self
            .editor
            .selected_annotation()
            .filter(|a| matches!(a.kind, AnnotationKind::Shape { .. }))
            .cloned()
        else {
            return;
        };
        let Some(frame) = annotation_frames::frame_of(&a) else {
            return;
        };
        let factor = if direction > 0 {
            SHAPE_SCALE_STEP
        } else {
            1.0 / SHAPE_SCALE_STEP
        };
        let after = annotation_frames::with_frame(
            &a,
            shape_constraints::scale_about(frame, factor, MIN_SHAPE_SIZE),
        );
        self.editor.doc.replace(after.clone());
        self.editor.record_change(a, after);
    }

    /// The wheel on a sticker with the sticker tool: resize it about its centre.
    fn scale_sticker_under_cursor(&mut self, direction: i32) -> bool {
        let Some(a) = self
            .editor
            .annotation_at(self.cursor)
            .filter(|a| matches!(a.kind, AnnotationKind::Sticker { .. }))
            .cloned()
        else {
            return false;
        };
        let Some(frame) = annotation_frames::frame_of(&a) else {
            return false;
        };
        let factor = if direction > 0 { 1.1 } else { 1.0 / 1.1 };
        let after =
            annotation_frames::with_frame(&a, shape_constraints::scale_about(frame, factor, 16.0));
        self.editor.doc.replace(after.clone());
        self.editor.record_change(a, after);
        true
    }

    /// Alt+C: the screen colour under the cursor becomes the tool's colour (keeping its
    /// opacity), and the loupe says so for a moment.
    fn pick_screen_color(&mut self) {
        self.cursor = self.cursor_local();
        if let Some(c) = self.loupe_color() {
            self.editor.color_picked(c);
            self.loupe.picked = true;
            self.start_timer(super::TIMER_LOUPE_FLASH, 1200);
        }
    }
}
