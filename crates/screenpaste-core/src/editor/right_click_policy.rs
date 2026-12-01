//! What a right-click in the capture overlay does (C# `Editor/RightClickPolicy.cs`).
//!
//! The capture overlay's one right-click rule, Snipaste-style: each click undoes the
//! innermost thing in progress. Framing, it cancels the drag, else leaves. Editing, it finishes
//! a line strip, ends the text, lets a fill tool mark an area, deselects, drops the tool, and
//! finally discards the region to frame again (asking first when annotations would be lost), so
//! the next right-click leaves. Pure, so the precedence is unit tested; the window executes it.

use super::tool_kind::ToolKind;
use crate::capture::overlay_key_router::OverlayPhase;

/// What a right-click in the capture overlay does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RightClickAction {
    /// Nothing: the click is left alone.
    #[default]
    None,
    /// Framing: drop the rubber band and go back to hovering.
    CancelDrag,
    /// Finish the text being typed.
    CommitText,
    /// Clear the annotation selection.
    Deselect,
    /// Finish the line strip being clicked out.
    FinishLineStrip,
    /// Finish the tool: back to move mode (no tool).
    DropTool,
    /// A fill tool marks (the eraser: clears) the UI element under the cursor.
    AutoMarkElement,
    /// A fill tool, clicked outside the region, marks all of it.
    MarkWholeArea,
    /// Discard the region and frame a new one.
    ReturnToSelecting,
    /// The same, asking first: annotations would be lost.
    ConfirmThenReturn,
    /// Leave the capture.
    Abort,
}

/// Everything about the overlay's state that decides what a right-click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RightClickContext {
    pub phase: OverlayPhase,
    /// The left button is held: framing, drawing, moving or resizing.
    pub dragging: bool,
    /// A text annotation is being typed.
    pub text_active: bool,
    /// The line tool is clicking out a strip.
    pub line_strip_active: bool,
    /// An annotation is selected.
    pub has_selection: bool,
    pub tool: ToolKind,
    /// The region holds at least one annotation (ink included).
    pub has_annotations: bool,
    /// The click landed inside the chosen region.
    pub inside_region: bool,
    /// UI element detection can find the element under the cursor.
    pub auto_detect_available: bool,
}

/// The innermost thing in progress a right-click undoes (see the module docs).
pub fn decide(ctx: RightClickContext) -> RightClickAction {
    if ctx.phase == OverlayPhase::Selecting {
        return if ctx.dragging {
            RightClickAction::CancelDrag
        } else {
            RightClickAction::Abort
        };
    }

    // The held left button owns the gesture; tearing the region down under it would
    // leave the drag working on a phase that is gone.
    if ctx.dragging {
        return RightClickAction::None;
    }
    if ctx.line_strip_active {
        return RightClickAction::FinishLineStrip;
    }
    if ctx.text_active {
        return RightClickAction::CommitText;
    }
    if marks_areas(ctx.tool) {
        if !ctx.inside_region {
            return RightClickAction::MarkWholeArea;
        }
        if ctx.auto_detect_available {
            return RightClickAction::AutoMarkElement;
        }
    }
    if ctx.has_selection {
        return RightClickAction::Deselect;
    }
    if ctx.tool != ToolKind::None {
        return RightClickAction::DropTool;
    }
    if ctx.has_annotations {
        RightClickAction::ConfirmThenReturn
    } else {
        RightClickAction::ReturnToSelecting
    }
}

/// The fill-type tools, which a right-click turns into a whole-area or element mark rather
/// than finishing; the eraser clears that area instead.
pub fn marks_areas(tool: ToolKind) -> bool {
    matches!(tool, ToolKind::Shape | ToolKind::Blur | ToolKind::Eraser)
}

/// The capture overlay's one right-click rule, Snipaste-style: each click undoes the
/// innermost thing in progress. Framing: cancel the drag, else leave. Editing: finish the
/// line strip, end the text, deselect, drop the tool, then discard the area and frame again
/// (asking first when annotations would be lost). A fill tool (shape, blur, eraser) marks
/// areas instead of finishing.
#[cfg(test)]
mod tests {
    use super::*;

    fn selecting() -> RightClickContext {
        RightClickContext {
            phase: OverlayPhase::Selecting,
            ..RightClickContext::default()
        }
    }

    fn editing() -> RightClickContext {
        RightClickContext {
            phase: OverlayPhase::Editing,
            inside_region: true,
            tool: ToolKind::None,
            ..RightClickContext::default()
        }
    }

    // ---------------------------------------------------------------- selecting ---

    #[test]
    fn selecting_with_no_area_chosen_aborts_the_capture() {
        assert_eq!(decide(selecting()), RightClickAction::Abort);
    }

    #[test]
    fn selecting_mid_drag_cancels_the_drag_only() {
        let ctx = RightClickContext {
            dragging: true,
            ..selecting()
        };

        assert_eq!(decide(ctx), RightClickAction::CancelDrag);
    }

    #[test]
    fn selecting_ignores_editing_state() {
        // Leftovers from an earlier editing pass never keep the overlay open.
        let ctx = RightClickContext {
            has_selection: true,
            has_annotations: true,
            tool: ToolKind::Shape,
            ..selecting()
        };

        assert_eq!(decide(ctx), RightClickAction::Abort);
    }

    // ---------------------------------------------------------------- editing ---

    #[test]
    fn editing_mid_drag_is_left_to_the_drag() {
        // Drawing, moving or resizing owns the held left button; a right-click must not
        // tear the region down underneath it.
        let ctx = RightClickContext {
            dragging: true,
            text_active: true,
            has_annotations: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::None);
    }

    #[test]
    fn editing_while_drawing_a_line_strip_finishes_it() {
        let ctx = RightClickContext {
            line_strip_active: true,
            tool: ToolKind::Line,
            has_selection: true,
            has_annotations: true,
            auto_detect_available: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::FinishLineStrip);
    }

    #[test]
    fn editing_while_drawing_a_line_strip_outside_the_region_still_finishes_it() {
        let ctx = RightClickContext {
            line_strip_active: true,
            tool: ToolKind::Line,
            inside_region: false,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::FinishLineStrip);
    }

    #[test]
    fn editing_mid_drag_leaves_a_line_strip_to_the_drag() {
        let ctx = RightClickContext {
            line_strip_active: true,
            dragging: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::None);
    }

    #[test]
    fn editing_while_typing_commits_the_text_first() {
        let ctx = RightClickContext {
            text_active: true,
            has_selection: true,
            tool: ToolKind::Text,
            has_annotations: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::CommitText);
    }

    #[test]
    fn editing_while_typing_commits_before_a_fill_tool_marks() {
        let ctx = RightClickContext {
            text_active: true,
            tool: ToolKind::Shape,
            inside_region: false,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::CommitText);
    }

    #[test]
    fn editing_with_a_selection_deselects() {
        let ctx = RightClickContext {
            has_selection: true,
            has_annotations: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::Deselect);
    }

    #[test]
    fn editing_with_a_selection_deselects_before_dropping_the_tool() {
        for tool in [ToolKind::MarkerPen, ToolKind::Text, ToolKind::Line] {
            let ctx = RightClickContext {
                has_selection: true,
                tool,
                ..editing()
            };

            assert_eq!(decide(ctx), RightClickAction::Deselect, "{tool:?}");
        }
    }

    #[test]
    fn editing_with_a_tool_active_drops_back_to_move_mode() {
        let tools = [
            ToolKind::MarkerPen,
            ToolKind::Highlighter,
            ToolKind::Text,
            ToolKind::Line,
            ToolKind::Sticker,
            ToolKind::Magnify,
            ToolKind::Number,
        ];
        for tool in tools {
            let ctx = RightClickContext {
                tool,
                has_annotations: true,
                auto_detect_available: true,
                ..editing()
            };

            assert_eq!(decide(ctx), RightClickAction::DropTool, "{tool:?}");
        }
    }

    #[test]
    fn editing_with_nothing_left_to_finish_returns_to_selecting() {
        assert_eq!(decide(editing()), RightClickAction::ReturnToSelecting);
    }

    #[test]
    fn editing_with_annotations_asks_before_returning_to_selecting() {
        let ctx = RightClickContext {
            has_annotations: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::ConfirmThenReturn);
    }

    #[test]
    fn editing_outside_the_region_with_no_tool_still_returns_to_selecting() {
        let ctx = RightClickContext {
            inside_region: false,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::ReturnToSelecting);
    }

    // ---------------------------------------------------------------- fill tools ---

    #[test]
    fn editing_a_fill_tool_outside_the_region_marks_the_whole_area() {
        for tool in [ToolKind::Shape, ToolKind::Blur, ToolKind::Eraser] {
            let ctx = RightClickContext {
                tool,
                inside_region: false,
                has_selection: true,
                ..editing()
            };

            assert_eq!(decide(ctx), RightClickAction::MarkWholeArea, "{tool:?}");
        }
    }

    #[test]
    fn editing_a_fill_tool_inside_the_region_marks_the_element_under_the_cursor() {
        for tool in [ToolKind::Shape, ToolKind::Blur, ToolKind::Eraser] {
            let ctx = RightClickContext {
                tool,
                auto_detect_available: true,
                has_selection: true,
                ..editing()
            };

            assert_eq!(decide(ctx), RightClickAction::AutoMarkElement, "{tool:?}");
        }
    }

    #[test]
    fn editing_a_fill_tool_without_auto_detect_finishes_like_any_other_tool() {
        for tool in [ToolKind::Shape, ToolKind::Blur] {
            let ctx = RightClickContext { tool, ..editing() };

            assert_eq!(decide(ctx), RightClickAction::DropTool, "{tool:?}");
        }
    }

    #[test]
    fn editing_an_other_tool_outside_the_region_does_not_mark() {
        let ctx = RightClickContext {
            tool: ToolKind::MarkerPen,
            inside_region: false,
            auto_detect_available: true,
            ..editing()
        };

        assert_eq!(decide(ctx), RightClickAction::DropTool);
    }

    #[test]
    fn marks_areas_is_true_for_the_fill_tools() {
        let rows = [
            (ToolKind::Shape, true),
            (ToolKind::Blur, true),
            (ToolKind::Eraser, true),
            (ToolKind::Number, false),
            (ToolKind::None, false),
            (ToolKind::MarkerPen, false),
            (ToolKind::Line, false),
            (ToolKind::Magnify, false),
        ];
        for (tool, expected) in rows {
            assert_eq!(marks_areas(tool), expected, "{tool:?}");
        }
    }
}
