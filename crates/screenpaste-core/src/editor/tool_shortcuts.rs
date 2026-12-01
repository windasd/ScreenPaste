//! What the annotation tool keys do (C# `Editor/ToolShortcuts.cs`).
//!
//! Ctrl+0..9 choose a tool by Snipaste's meaning (ScreenPaste's toolbar keeps its own order),
//! Ctrl+Tab cycles through the toolbar, and Tab flips the current tool's variant. Which keys
//! they are is the user's ([`crate::settings::shortcut_actions`]); which context a key works
//! in is [`crate::capture::overlay_key_router`]'s. Pure, so it is unit tested.

use super::tool_kind::{BlurKind, ShapeKind, ToolKind};

/// Ctrl+digit, indexed by the digit. None would mark a Snipaste tool ScreenPaste does not have.
pub const SNIPASTE_LAYOUT: [ToolKind; 10] = [
    ToolKind::Sticker,     // Ctrl+0: ScreenPaste's own, Snipaste has no tool here
    ToolKind::Shape,       // Ctrl+1: rectangle / ellipse
    ToolKind::Line,        // Ctrl+2: line / arrow
    ToolKind::MarkerPen,   // Ctrl+3: Snipaste's pencil
    ToolKind::Highlighter, // Ctrl+4: Snipaste's marker
    ToolKind::Blur,        // Ctrl+5: mosaic / blur
    ToolKind::Text,        // Ctrl+6
    ToolKind::Number,      // Ctrl+7: number marker
    ToolKind::Magnify,     // Ctrl+8
    ToolKind::Eraser,      // Ctrl+9
];

/// What Ctrl+Tab steps through: the toolbar order, without the sticker tool, which opens a
/// file dialog when no image has been placed yet.
pub const CYCLE_ORDER: [ToolKind; 9] = [
    ToolKind::MarkerPen,
    ToolKind::Highlighter,
    ToolKind::Text,
    ToolKind::Shape,
    ToolKind::Line,
    ToolKind::Blur,
    ToolKind::Magnify,
    ToolKind::Number,
    ToolKind::Eraser,
];

/// The tool `step` places after `current` in `order`, wrapping around and skipping None.
/// From no tool (or one not in the order) a forward step starts at the first tool and a
/// backward one at the last.
pub fn cycle(order: &[ToolKind], current: ToolKind, step: i32) -> ToolKind {
    let tools: Vec<ToolKind> = order
        .iter()
        .copied()
        .filter(|&t| t != ToolKind::None)
        .collect();
    let (Some(&first), Some(&last)) = (tools.first(), tools.last()) else {
        return current;
    };
    if step == 0 {
        return current;
    }

    match tools.iter().position(|&t| t == current) {
        None if step > 0 => first,
        None => last,
        Some(at) => {
            let n = tools.len() as i64;
            tools[(at as i64 + i64::from(step)).rem_euclid(n) as usize]
        }
    }
}

/// Tab with the shape tool: rectangle, rounded rectangle, ellipse, and round.
pub fn next_shape_kind(kind: ShapeKind) -> ShapeKind {
    match kind {
        ShapeKind::Rectangle => ShapeKind::RoundedRectangle,
        ShapeKind::RoundedRectangle => ShapeKind::Ellipse,
        ShapeKind::Ellipse => ShapeKind::Rectangle,
    }
}

/// Tab with the blur tool: Gaussian and mosaic.
pub fn next_blur_kind(kind: BlurKind) -> BlurKind {
    match kind {
        BlurKind::Gaussian => BlurKind::Mosaic,
        BlurKind::Mosaic => BlurKind::Gaussian,
    }
}

/// The tools whose variant Tab flips: the shape (and the magnifier's frame) kind, line or
/// arrow, Gaussian or mosaic.
pub fn has_variant(tool: ToolKind) -> bool {
    matches!(
        tool,
        ToolKind::Shape | ToolKind::Line | ToolKind::Blur | ToolKind::Magnify
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------------------------------------------------------------- Ctrl+Tab ---

    const ORDER: [ToolKind; 3] = [ToolKind::MarkerPen, ToolKind::Text, ToolKind::Blur];

    #[test]
    fn cycle_steps_through_the_order() {
        assert_eq!(cycle(&ORDER, ToolKind::MarkerPen, 1), ToolKind::Text);
        assert_eq!(cycle(&ORDER, ToolKind::Text, -1), ToolKind::MarkerPen);
    }

    #[test]
    fn cycle_wraps_around_at_both_ends() {
        assert_eq!(cycle(&ORDER, ToolKind::Blur, 1), ToolKind::MarkerPen);
        assert_eq!(cycle(&ORDER, ToolKind::MarkerPen, -1), ToolKind::Blur);
    }

    #[test]
    fn cycle_from_no_tool_starts_at_the_first_or_the_last() {
        assert_eq!(cycle(&ORDER, ToolKind::None, 1), ToolKind::MarkerPen);
        assert_eq!(cycle(&ORDER, ToolKind::None, -1), ToolKind::Blur);
    }

    #[test]
    fn cycle_from_a_tool_outside_the_order_starts_at_the_first_or_the_last() {
        assert_eq!(cycle(&ORDER, ToolKind::Sticker, 1), ToolKind::MarkerPen);
        assert_eq!(cycle(&ORDER, ToolKind::Sticker, -1), ToolKind::Blur);
    }

    #[test]
    fn cycle_skips_none() {
        let order = [ToolKind::MarkerPen, ToolKind::None, ToolKind::Text];

        assert_eq!(cycle(&order, ToolKind::MarkerPen, 1), ToolKind::Text);
        assert_eq!(cycle(&order, ToolKind::Text, 1), ToolKind::MarkerPen);
    }

    #[test]
    fn cycle_over_an_empty_order_keeps_the_current_tool() {
        assert_eq!(cycle(&[], ToolKind::Text, 1), ToolKind::Text);
    }

    #[test]
    fn cycle_order_is_the_toolbar_order_without_the_sticker_dialog() {
        assert_eq!(
            CYCLE_ORDER,
            [
                ToolKind::MarkerPen,
                ToolKind::Highlighter,
                ToolKind::Text,
                ToolKind::Shape,
                ToolKind::Line,
                ToolKind::Blur,
                ToolKind::Magnify,
                ToolKind::Number,
                ToolKind::Eraser,
            ]
        );
    }

    // ---------------------------------------------------------------- Tab ---

    #[test]
    fn next_shape_kind_cycles_rectangle_rounded_ellipse() {
        let rows = [
            (ShapeKind::Rectangle, ShapeKind::RoundedRectangle),
            (ShapeKind::RoundedRectangle, ShapeKind::Ellipse),
            (ShapeKind::Ellipse, ShapeKind::Rectangle),
        ];
        for (kind, expected) in rows {
            assert_eq!(next_shape_kind(kind), expected);
        }
    }

    #[test]
    fn next_blur_kind_toggles_gaussian_and_mosaic() {
        let rows = [
            (BlurKind::Gaussian, BlurKind::Mosaic),
            (BlurKind::Mosaic, BlurKind::Gaussian),
        ];
        for (kind, expected) in rows {
            assert_eq!(next_blur_kind(kind), expected);
        }
    }

    #[test]
    fn has_variant_only_for_tools_tab_can_flip() {
        let rows = [
            (ToolKind::Shape, true),
            (ToolKind::Line, true),
            (ToolKind::Blur, true),
            (ToolKind::Magnify, true),
            (ToolKind::None, false),
            (ToolKind::MarkerPen, false),
            (ToolKind::Text, false),
            (ToolKind::Sticker, false),
            (ToolKind::Number, false),
            (ToolKind::Eraser, false),
        ];
        for (tool, expected) in rows {
            assert_eq!(has_variant(tool), expected, "{tool:?}");
        }
    }
}
