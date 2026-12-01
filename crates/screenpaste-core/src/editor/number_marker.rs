//! The number-marker annotation (C# `NumberMarker.cs`, its pure parts): a filled circle
//! centred on the click with its number in the middle, white or black, whichever reads
//! better on the circle's colour. The look is pure ([`frame`], [`font_size_for`],
//! [`text_color_for`]), so it is unit tested; the renderer draws the circle and the number
//! (bold [`FONT_FAMILY`]) from an [`AnnotationKind::Number`].

use crate::color::Color;
use crate::editor::annotation::{Annotation, AnnotationKind, NumberMarkerSpec};
use crate::editor::tool_kind::ToolKind;
use crate::geom::{Point, Rect};

/// The number's font, drawn bold and centred in the circle.
pub const FONT_FAMILY: &str = "Segoe UI";

/// Relative luminance above which black text reads better than white. Lower than WCAG's
/// crossover on purpose: white on the default red is what Snipaste and most tools show.
const LIGHT_FILL: f64 = 0.5;

/// The circle's bounds for a click at `center`.
pub fn frame(center: Point, diameter: f64) -> Rect {
    Rect::new(
        center.x - diameter / 2.0,
        center.y - diameter / 2.0,
        diameter,
        diameter,
    )
}

/// The number's font size: smaller as it gets longer, so three digits still fit.
pub fn font_size_for(diameter: f64, number: i32) -> f64 {
    let digits = number.unsigned_abs().to_string().len();
    let share = match digits {
        0 | 1 => 0.6,
        2 => 0.5,
        _ => 0.4,
    };
    diameter * share
}

/// White on a dark or saturated fill, black on a light one; the fill's opacity is ignored.
pub fn text_color_for(fill: Color) -> Color {
    let luminance = 0.2126 * linear(fill.r) + 0.7152 * linear(fill.g) + 0.0722 * linear(fill.b);
    if luminance > LIGHT_FILL {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// The marker for `spec`, centred on `center` (region-local px).
pub fn create(spec: NumberMarkerSpec, center: Point) -> Annotation {
    Annotation::new(AnnotationKind::Number { center, spec })
}

/// The marker's spec, or `None` for any other annotation.
pub fn spec_of(annotation: &Annotation) -> Option<NumberMarkerSpec> {
    match &annotation.kind {
        AnnotationKind::Number { spec, .. } => Some(*spec),
        _ => None,
    }
}

/// The marker with another size, colour or number, centred where it was; any other
/// annotation unchanged.
pub fn with_spec(annotation: &Annotation, spec: NumberMarkerSpec) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Number { center, .. } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Number {
                center: *center,
                spec,
            },
        },
        _ => annotation.clone(),
    }
}

/// Whether a press with `tool` on an annotation picks it up to move it. The number tool is
/// used on top of other annotations (it numbers what a frame encloses), so it only picks up
/// another number marker and otherwise places its own; every other tool picks up whatever it
/// is pressed on.
pub fn press_grabs(tool: ToolKind, on_number_marker: bool) -> bool {
    tool != ToolKind::Number || on_number_marker
}

/// sRGB channel to linear light (WCAG relative luminance).
fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from NumberMarkerTests.cs.

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 5e-7, "{actual} != {expected}");
    }

    #[test]
    fn frame_is_the_circle_centred_on_the_click() {
        assert_eq!(
            frame(Point::new(100.0, 50.0), 28.0),
            Rect::new(86.0, 36.0, 28.0, 28.0)
        );
    }

    #[test]
    fn font_size_for_shrinks_the_text_as_the_number_gets_longer() {
        for (diameter, number, expected) in [
            (28.0, 1, 16.8),
            (28.0, 9, 16.8),
            (28.0, 12, 14.0),
            (28.0, 123, 11.2),
            (40.0, 7, 24.0),
        ] {
            assert_close(font_size_for(diameter, number), expected);
        }
    }

    #[test]
    fn text_color_for_a_dark_or_saturated_fill_is_white() {
        for (r, g, b) in [
            (0xFF, 0x3B, 0x30), // the default red
            (0x00, 0x00, 0x00),
            (0x3D, 0xA9, 0xFC), // the palette's blue
            (0x32, 0xCD, 0x32), // lime green
        ] {
            assert_eq!(text_color_for(Color::from_rgb(r, g, b)), Color::WHITE);
        }
    }

    #[test]
    fn text_color_for_a_light_fill_is_black() {
        for (r, g, b) in [
            (0xFF, 0xFF, 0xFF),
            (0xFF, 0xEB, 0x3B), // the palette's yellow
        ] {
            assert_eq!(text_color_for(Color::from_rgb(r, g, b)), Color::BLACK);
        }
    }

    #[test]
    fn text_color_for_ignores_the_fills_opacity() {
        assert_eq!(
            text_color_for(Color::from_argb(0x40, 0xFF, 0xFF, 0xFF)),
            Color::BLACK
        );
    }

    #[test]
    fn press_grabs_the_number_tool_places_its_marker_over_other_annotations() {
        assert!(!press_grabs(ToolKind::Number, false));
    }

    #[test]
    fn press_grabs_the_number_tool_picks_up_a_number_marker() {
        assert!(press_grabs(ToolKind::Number, true));
    }

    #[test]
    fn press_grabs_other_tools_pick_up_any_annotation() {
        for tool in [
            ToolKind::None,
            ToolKind::MarkerPen,
            ToolKind::Text,
            ToolKind::Shape,
            ToolKind::Line,
            ToolKind::Blur,
            ToolKind::Magnify,
        ] {
            assert!(press_grabs(tool, false), "{tool}");
            assert!(press_grabs(tool, true), "{tool}");
        }
    }

    #[test]
    fn with_spec_stays_centred_and_keeps_the_id() {
        let red = Color::from_rgb(255, 0, 0);
        let marker = create(
            NumberMarkerSpec {
                number: 3,
                diameter: 28.0,
                fill: red,
            },
            Point::new(100.0, 50.0),
        );
        let bigger = NumberMarkerSpec {
            number: 3,
            diameter: 40.0,
            fill: red,
        };

        let resized = with_spec(&marker, bigger);

        assert_eq!(resized.id, marker.id);
        assert_eq!(spec_of(&resized), Some(bigger));
        assert_eq!(resized.bounds(), Rect::new(80.0, 30.0, 40.0, 40.0));
    }
}
