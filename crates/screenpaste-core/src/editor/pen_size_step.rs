//! The wheel, 1 / 2 and [ / ] make the current tool thinner or thicker: the pen width, the
//! font size for text, the strength for blur, the border for a magnifier, the circle for a
//! number marker and the eraser's size, each within its toolbar slider's range. The wheel on
//! a colour swatch steps the colour's opacity the same way. A value the slider was dragged
//! to lands on the step grid on its first step (C# `PenSizeStep.cs`).

use crate::editor::color_format::round_half_even;
use crate::editor::handle_geometry::clamp;
use crate::editor::tool_kind::ToolKind;

/// The values a tool's width slider allows, and how far one wheel notch or key moves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenSizeRange {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl PenSizeRange {
    pub const fn new(min: f64, max: f64, step: f64) -> Self {
        Self { min, max, step }
    }
}

/// The pen opacity slider's range, in 5% steps; colours with an alpha share it.
pub const OPACITY_RANGE: PenSizeRange = PenSizeRange::new(0.1, 1.0, 0.05);

/// How close (in steps) a value must be to a grid point to count as on it: absorbs a
/// colour's alpha being a byte (45% is stored as 115/255) and floating-point noise.
const GRID_TOLERANCE: f64 = 0.05;
const DECIMALS: i32 = 6;

/// The range the tool's width slider allows, or `None` for a tool without one.
pub fn range_of(tool: ToolKind) -> Option<PenSizeRange> {
    match tool {
        ToolKind::MarkerPen | ToolKind::Highlighter => Some(PenSizeRange::new(1.0, 40.0, 1.0)),
        ToolKind::Shape | ToolKind::Line => Some(PenSizeRange::new(1.0, 20.0, 1.0)),
        ToolKind::Text => Some(PenSizeRange::new(10.0, 96.0, 2.0)),
        ToolKind::Blur => Some(PenSizeRange::new(2.0, 40.0, 2.0)),
        ToolKind::Magnify => Some(PenSizeRange::new(0.0, 12.0, 1.0)),
        ToolKind::Number => Some(PenSizeRange::new(16.0, 64.0, 2.0)),
        ToolKind::Eraser => Some(PenSizeRange::new(4.0, 60.0, 2.0)),
        ToolKind::None | ToolKind::Sticker => None,
    }
}

/// The tool's width one step in `direction` (its sign) from `value`; unchanged for a tool
/// without a width.
pub fn next(tool: ToolKind, value: f64, direction: i32) -> f64 {
    range_of(tool).map_or(value, |range| next_in_range(range, value, direction))
}

/// The opacity one 5% step in `direction` from `opacity`.
pub fn next_opacity(opacity: f64, direction: i32) -> f64 {
    next_in_range(OPACITY_RANGE, opacity, direction)
}

/// The next grid point (a multiple of the step) past `value` in `direction`, held inside
/// the range.
pub fn next_in_range(range: PenSizeRange, value: f64, direction: i32) -> f64 {
    if direction == 0 || range.step <= 0.0 {
        return value;
    }

    let q = value / range.step;
    let nearest = round_half_even(q);
    let q = if (q - nearest).abs() < GRID_TOLERANCE {
        nearest
    } else {
        q
    };

    let next = if direction > 0 {
        q.floor() + 1.0
    } else {
        q.ceil() - 1.0
    };
    round_to(clamp(next * range.step, range.min, range.max), DECIMALS)
}

/// C# `Math.Round(value, decimals)`: to `decimals` places, ties to even.
fn round_to(value: f64, decimals: i32) -> f64 {
    // Past this every double is already a whole number at the precision asked for.
    const ROUND_LIMIT: f64 = 1e16;
    if value.abs() >= ROUND_LIMIT {
        return value;
    }
    let power = 10f64.powi(decimals);
    round_half_even(value * power) / power
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from PenSizeStepTests.cs.

    const UP: i32 = 1;
    const DOWN: i32 = -1;

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 5e-10, "{actual} != {expected}");
    }

    #[test]
    fn next_steps_by_the_tools_step() {
        for (tool, value, direction, expected) in [
            (ToolKind::MarkerPen, 4.0, UP, 5.0),
            (ToolKind::Highlighter, 18.0, DOWN, 17.0),
            (ToolKind::Shape, 3.0, UP, 4.0),
            (ToolKind::Line, 3.0, DOWN, 2.0),
            (ToolKind::Text, 24.0, UP, 26.0),
            (ToolKind::Text, 24.0, DOWN, 22.0),
            (ToolKind::Blur, 12.0, UP, 14.0),
            (ToolKind::Magnify, 3.0, UP, 4.0),
            (ToolKind::Number, 28.0, UP, 30.0),
            (ToolKind::Eraser, 16.0, DOWN, 14.0),
        ] {
            assert_close(next(tool, value, direction), expected);
        }
    }

    #[test]
    fn next_stops_at_the_ends_of_the_range() {
        for (tool, value, direction, expected) in [
            (ToolKind::MarkerPen, 40.0, UP, 40.0),
            (ToolKind::MarkerPen, 1.0, DOWN, 1.0),
            (ToolKind::Shape, 20.0, UP, 20.0),
            (ToolKind::Line, 1.0, DOWN, 1.0),
            (ToolKind::Text, 96.0, UP, 96.0),
            (ToolKind::Text, 10.0, DOWN, 10.0),
            (ToolKind::Blur, 40.0, UP, 40.0),
            (ToolKind::Blur, 2.0, DOWN, 2.0),
            (ToolKind::Magnify, 0.0, DOWN, 0.0),
            (ToolKind::Magnify, 12.0, UP, 12.0),
            (ToolKind::Number, 64.0, UP, 64.0),
            (ToolKind::Number, 16.0, DOWN, 16.0),
            (ToolKind::Eraser, 4.0, DOWN, 4.0),
            (ToolKind::Eraser, 60.0, UP, 60.0),
        ] {
            assert_close(next(tool, value, direction), expected);
        }
    }

    #[test]
    fn next_from_a_dragged_slider_value_lands_on_the_step_grid() {
        for (value, direction, expected) in [
            (4.4, UP, 5.0),
            (4.4, DOWN, 4.0),
            (4.6, UP, 5.0),
            (4.6, DOWN, 4.0),
        ] {
            assert_close(next(ToolKind::MarkerPen, value, direction), expected);
        }
    }

    #[test]
    fn next_for_text_lands_on_even_sizes() {
        for (value, direction, expected) in [(23.7, UP, 24.0), (23.7, DOWN, 22.0)] {
            assert_close(next(ToolKind::Text, value, direction), expected);
        }
    }

    #[test]
    fn next_pulls_a_value_from_outside_the_range_back_in() {
        for (value, direction, expected) in [(55.0, DOWN, 40.0), (0.5, UP, 1.0)] {
            assert_close(next(ToolKind::MarkerPen, value, direction), expected);
        }
    }

    #[test]
    fn next_for_a_tool_without_a_width_changes_nothing() {
        for tool in [ToolKind::None, ToolKind::Sticker] {
            assert_close(next(tool, 7.3, UP), 7.3);
            assert_eq!(range_of(tool), None);
        }
    }

    #[test]
    fn next_with_no_direction_changes_nothing() {
        assert_close(next(ToolKind::MarkerPen, 7.3, 0), 7.3);
    }

    #[test]
    fn range_of_matches_the_toolbar_sliders() {
        let r = PenSizeRange::new;
        assert_eq!(range_of(ToolKind::MarkerPen), Some(r(1.0, 40.0, 1.0)));
        assert_eq!(range_of(ToolKind::Highlighter), Some(r(1.0, 40.0, 1.0)));
        assert_eq!(range_of(ToolKind::Shape), Some(r(1.0, 20.0, 1.0)));
        assert_eq!(range_of(ToolKind::Line), Some(r(1.0, 20.0, 1.0)));
        assert_eq!(range_of(ToolKind::Text), Some(r(10.0, 96.0, 2.0)));
        assert_eq!(range_of(ToolKind::Blur), Some(r(2.0, 40.0, 2.0)));
        assert_eq!(range_of(ToolKind::Magnify), Some(r(0.0, 12.0, 1.0)));
        assert_eq!(range_of(ToolKind::Number), Some(r(16.0, 64.0, 2.0)));
        assert_eq!(range_of(ToolKind::Eraser), Some(r(4.0, 60.0, 2.0)));
    }

    // ------------------------------------------------------------ opacity ---

    #[test]
    fn next_opacity_steps_by_five_percent_within_the_sliders_range() {
        for (opacity, direction, expected) in [
            (0.45, UP, 0.5),
            (0.45, DOWN, 0.4),
            (1.0, UP, 1.0),
            (0.1, DOWN, 0.1),
            (0.42, UP, 0.45),
        ] {
            assert_close(next_opacity(opacity, direction), expected);
        }
    }

    #[test]
    fn next_opacity_from_a_byte_alpha_still_moves_down() {
        // A colour's alpha is a byte: 45% is stored as 115/255 = 0.45098..., which must not
        // round back up to the same byte on the way down.
        let from_byte = round_half_even(0.45 * 255.0) / 255.0;

        let down = next_opacity(from_byte, DOWN);

        assert_close(down, 0.4);
        assert_ne!(
            round_half_even(from_byte * 255.0),
            round_half_even(down * 255.0)
        );
    }
}
