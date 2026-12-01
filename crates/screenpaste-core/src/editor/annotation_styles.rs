//! An annotation's look read back and set again, so the toolbar can edit an annotation
//! after it was drawn (C# `AnnotationStyles.cs`): rectangles and ellipses
//! ([`ShapeStyle`]), lines ([`LineStyle`]) and text ([`TextStyle`]); blurs and magnifiers
//! keep a spec of their own ([`BlurSpec`], [`MagnifySpec`]), number markers too
//! ([`crate::editor::number_marker::with_spec`]). Which tool's options edit an annotation
//! is [`tool_of`]. Every setter keeps the annotation's id and place.

use crate::editor::annotation::{
    Annotation, AnnotationKind, BlurSpec, LineStyle, MagnifySpec, ShapeStyle, TextStyle,
};
use crate::editor::arrow_geometry::{self, ArrowShape};
use crate::editor::tool_kind::ToolKind;
use crate::geom::Point;
use crate::rendering::magnify_geometry;

const MAX_CORNER_RADIUS: f64 = 16.0;

/// The tool whose toolbar options edit `annotation`, or `None` for one the toolbar does not
/// edit (ink).
pub fn tool_of(annotation: &Annotation) -> Option<ToolKind> {
    annotation.tool()
}

// ------------------------------------------------------------------ shapes ---

pub fn shape_style_of(annotation: &Annotation) -> Option<ShapeStyle> {
    match &annotation.kind {
        AnnotationKind::Shape { style, .. } => Some(*style),
        _ => None,
    }
}

/// The shape in `style`, in the same place: a rectangle may become an ellipse or back. (A
/// filled shape keeps its width too, for when it is made an outline again.) Any other
/// annotation unchanged.
pub fn with_shape_style(annotation: &Annotation, style: ShapeStyle) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Shape { frame, .. } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Shape {
                frame: *frame,
                style,
            },
        },
        _ => annotation.clone(),
    }
}

/// A rounded rectangle's corners: a third of its shorter side, at most 16 px.
pub fn corner_radius(width: f64, height: f64) -> f64 {
    if width.is_nan() || height.is_nan() {
        0.0
    } else {
        MAX_CORNER_RADIUS.min(width.min(height) / 3.0)
    }
}

// ------------------------------------------------------------------ lines ---

pub fn line_style_of(annotation: &Annotation) -> Option<LineStyle> {
    match &annotation.kind {
        AnnotationKind::Line { style, .. } => Some(*style),
        _ => None,
    }
}

/// The line through its points in `style`; any other annotation unchanged.
pub fn with_line_style(annotation: &Annotation, style: LineStyle) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Line { points, .. } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Line {
                points: points.clone(),
                style,
            },
        },
        _ => annotation.clone(),
    }
}

/// The line through other points (its ends, a strip's corners), as it looks; any other
/// annotation unchanged.
pub fn with_line_points(annotation: &Annotation, points: Vec<Point>) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Line { style, .. } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Line {
                points,
                style: *style,
            },
        },
        _ => annotation.clone(),
    }
}

/// What a line draws ([`arrow_geometry::build_polyline`]), or `None` for another annotation.
pub fn line_geometry(annotation: &Annotation) -> Option<ArrowShape> {
    match &annotation.kind {
        AnnotationKind::Line { points, style } => Some(arrow_geometry::build_polyline(
            points,
            style.width,
            style.arrow_start,
            style.arrow_end,
        )),
        _ => None,
    }
}

// ------------------------------------------------------------------ text ---

pub fn text_style_of(annotation: &Annotation) -> Option<TextStyle> {
    match &annotation.kind {
        AnnotationKind::Text { style, .. } => Some(style.clone()),
        _ => None,
    }
}

/// The text in `style`; a blank font name keeps the current font (C# kept it for a name
/// WPF could not read). Its laid-out size stays until the renderer measures it again. Any
/// other annotation unchanged.
pub fn with_text_style(annotation: &Annotation, style: TextStyle) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Text {
            origin,
            text,
            style: current,
            size,
        } => {
            let font = if style.font.trim().is_empty() {
                current.font.clone()
            } else {
                style.font
            };
            Annotation {
                id: annotation.id,
                kind: AnnotationKind::Text {
                    origin: *origin,
                    text: text.clone(),
                    style: TextStyle { font, ..style },
                    size: *size,
                },
            }
        }
        _ => annotation.clone(),
    }
}

// ------------------------------------------------------------------ blur, magnifier ---

pub fn blur_spec_of(annotation: &Annotation) -> Option<BlurSpec> {
    match &annotation.kind {
        AnnotationKind::Blur { spec, .. } => Some(*spec),
        _ => None,
    }
}

/// The blur with another kind or strength over the same area; any other annotation
/// unchanged.
pub fn with_blur_spec(annotation: &Annotation, spec: BlurSpec) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Blur { frame, .. } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Blur {
                frame: *frame,
                spec,
            },
        },
        _ => annotation.clone(),
    }
}

pub fn magnify_spec_of(annotation: &Annotation) -> Option<MagnifySpec> {
    match &annotation.kind {
        AnnotationKind::Magnify { spec, .. } => Some(*spec),
        _ => None,
    }
}

/// The magnifier with another look (`style`: shape, zoom, border, connector, shadow,
/// smoothing, what it enlarges), keeping its framed source (`style.source` is ignored) and
/// its view centred where it is (C# `MagnifyEffects.Restyle`). Any other annotation
/// unchanged.
pub fn with_magnify_style(annotation: &Annotation, style: MagnifySpec) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Magnify { view_origin, spec } => {
            let next = MagnifySpec {
                source: spec.source,
                ..style
            };
            Annotation {
                id: annotation.id,
                kind: AnnotationKind::Magnify {
                    view_origin: magnify_geometry::reframe(*view_origin, spec, &next),
                    spec: next,
                },
            }
        }
        _ => annotation.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::color::Color;
    use crate::editor::annotation::{NumberMarkerSpec, StrokeStyle};
    use crate::editor::annotation_frames::frame_of;
    use crate::editor::number_marker;
    use crate::editor::tool_kind::{BlurKind, ShapeKind};
    use crate::geom::{Rect, Size, Vector};
    use crate::image::BgraImage;

    // Ported from AnnotationStylesTests.cs, with model values in place of WPF elements.

    const RED: Color = Color::from_rgb(0xFF, 0x00, 0x00);
    const BLUE: Color = Color::from_rgb(0x00, 0x00, 0xFF);
    const LIME: Color = Color::from_rgb(0x00, 0xFF, 0x00);
    const YELLOW: Color = Color::from_rgb(0xFF, 0xFF, 0x00);

    fn shape(frame: Rect, style: ShapeStyle) -> Annotation {
        Annotation::new(AnnotationKind::Shape { frame, style })
    }

    fn shape_style(kind: ShapeKind, filled: bool, color: Color, width: f64) -> ShapeStyle {
        ShapeStyle {
            kind,
            filled,
            color,
            width,
        }
    }

    fn line(points: Vec<Point>, style: LineStyle) -> Annotation {
        Annotation::new(AnnotationKind::Line { points, style })
    }

    fn line_style(color: Color, width: f64, arrow_start: bool, arrow_end: bool) -> LineStyle {
        LineStyle {
            color,
            width,
            arrow_start,
            arrow_end,
        }
    }

    fn text_style(font: &str) -> TextStyle {
        TextStyle {
            font: font.to_owned(),
            size: 24.0,
            color: RED,
            bold: false,
            italic: false,
            strikethrough: false,
        }
    }

    fn text(style: TextStyle) -> Annotation {
        Annotation::new(AnnotationKind::Text {
            origin: Point::new(5.0, 5.0),
            text: "note".to_owned(),
            style,
            size: Size::new(40.0, 30.0),
        })
    }

    fn blur(kind: BlurKind, frame: Rect, strength: f64) -> Annotation {
        Annotation::new(AnnotationKind::Blur {
            frame,
            spec: BlurSpec { kind, strength },
        })
    }

    // ------------------------------------------------------------ kinds ---

    #[test]
    fn tool_of_names_the_tool_whose_options_edit_the_annotation() {
        let frame = Rect::new(0.0, 0.0, 20.0, 20.0);
        let outline = shape_style(ShapeKind::Rectangle, false, RED, 3.0);
        let ellipse = shape_style(ShapeKind::Ellipse, false, RED, 3.0);
        let ink = Annotation::new(AnnotationKind::Stroke {
            points: vec![Point::ORIGIN],
            style: StrokeStyle {
                color: RED,
                width: 4.0,
                highlighter: false,
            },
        });
        let sticker = Annotation::new(AnnotationKind::Sticker {
            frame,
            image: Arc::new(BgraImage::new(2, 2)),
        });
        let marker = number_marker::create(
            NumberMarkerSpec {
                number: 1,
                diameter: 28.0,
                fill: RED,
            },
            Point::ORIGIN,
        );
        let arrow = line(
            vec![Point::ORIGIN, Point::new(5.0, 5.0)],
            line_style(RED, 3.0, false, true),
        );

        assert_eq!(tool_of(&shape(frame, outline)), Some(ToolKind::Shape));
        assert_eq!(tool_of(&shape(frame, ellipse)), Some(ToolKind::Shape));
        assert_eq!(tool_of(&arrow), Some(ToolKind::Line));
        assert_eq!(tool_of(&text(text_style("Segoe UI"))), Some(ToolKind::Text));
        assert_eq!(
            tool_of(&blur(BlurKind::Mosaic, frame, 8.0)),
            Some(ToolKind::Blur)
        );
        assert_eq!(tool_of(&marker), Some(ToolKind::Number));
        assert_eq!(tool_of(&sticker), Some(ToolKind::Sticker));
        assert_eq!(tool_of(&ink), None); // ink is edited by no tool's options
    }

    // ------------------------------------------------------------ shapes ---

    #[test]
    fn shape_style_of_reads_kind_fill_colour_and_width() {
        let frame = Rect::new(0.0, 0.0, 60.0, 30.0);
        let outline = shape_style(ShapeKind::Rectangle, false, BLUE, 5.0);
        let rounded = shape_style(ShapeKind::RoundedRectangle, true, LIME, 2.0);
        let ellipse = shape_style(ShapeKind::Ellipse, false, RED, 3.0);

        assert_eq!(shape_style_of(&shape(frame, outline)), Some(outline));
        assert_eq!(shape_style_of(&shape(frame, rounded)), Some(rounded));
        assert_eq!(shape_style_of(&shape(frame, ellipse)), Some(ellipse));
        assert_eq!(
            shape_style_of(&line(
                vec![Point::ORIGIN; 2],
                line_style(RED, 3.0, false, false)
            )),
            None
        );
    }

    #[test]
    fn with_shape_style_restyles_the_same_shape() {
        let original = shape(
            Rect::new(0.0, 0.0, 60.0, 30.0),
            shape_style(ShapeKind::Rectangle, false, RED, 3.0),
        );
        let style = shape_style(ShapeKind::RoundedRectangle, true, BLUE, 7.0);

        let rounded = with_shape_style(&original, style);

        assert_eq!(rounded.id, original.id);
        assert_eq!(corner_radius(60.0, 30.0), 10.0); // a third of the shorter side, at most 16
        assert_eq!(corner_radius(300.0, 90.0), 16.0);
        assert_eq!(corner_radius(f64::NAN, 30.0), 0.0);
        assert_eq!(shape_style_of(&rounded), Some(style));
    }

    #[test]
    fn with_shape_style_turning_a_rectangle_into_an_ellipse_keeps_its_place() {
        let original = shape(
            Rect::new(12.0, 8.0, 60.0, 30.0),
            shape_style(ShapeKind::Rectangle, false, RED, 3.0),
        )
        .translated(Vector::new(4.0, 5.0));
        let style = shape_style(ShapeKind::Ellipse, false, RED, 3.0);

        let ellipse = with_shape_style(&original, style);

        assert_eq!(frame_of(&ellipse), Some(Rect::new(16.0, 13.0, 60.0, 30.0)));
        assert_eq!(shape_style_of(&ellipse), Some(style));
        // Moving the restyled shape leaves the original where it was.
        let moved = ellipse.translated(Vector::new(1.0, 1.0));
        assert_eq!(frame_of(&original), Some(Rect::new(16.0, 13.0, 60.0, 30.0)));
        assert_eq!(frame_of(&moved), Some(Rect::new(17.0, 14.0, 60.0, 30.0)));
    }

    // ------------------------------------------------------------ lines ---

    #[test]
    fn with_line_style_redraws_the_line_through_its_points() {
        let points = vec![Point::new(10.0, 10.0), Point::new(90.0, 10.0)];
        let original = line(points.clone(), line_style(RED, 3.0, false, true));
        let style = line_style(BLUE, 6.0, true, false);

        let restyled = with_line_style(&original, style);

        assert_eq!(line_style_of(&restyled), Some(style));
        match &restyled.kind {
            AnnotationKind::Line { points: now, .. } => assert_eq!(*now, points),
            other => panic!("not a line: {other:?}"),
        }
        let drawn = line_geometry(&restyled).expect("a line");
        assert!((drawn.bounds().left() - 10.0).abs() < 5e-4);
        assert_eq!(drawn.heads.len(), 1); // the arrowheads are filled in its colour
    }

    #[test]
    fn with_line_points_moves_its_ends_keeping_its_look() {
        let style = line_style(RED, 3.0, false, false);
        let original = line(vec![Point::new(10.0, 10.0), Point::new(90.0, 10.0)], style);

        let moved = with_line_points(
            &original,
            vec![Point::new(10.0, 10.0), Point::new(10.0, 70.0)],
        );

        match &moved.kind {
            AnnotationKind::Line { points, .. } => assert_eq!(points[1], Point::new(10.0, 70.0)),
            other => panic!("not a line: {other:?}"),
        }
        let drawn = line_geometry(&moved).expect("a line");
        assert!((drawn.bounds().height - 60.0).abs() < 5e-4);
        assert_eq!(line_style_of(&moved), Some(style));
    }

    // ------------------------------------------------------------ text ---

    #[test]
    fn text_style_round_trips() {
        let original = text(text_style("Segoe UI"));
        let style = TextStyle {
            font: "Consolas".to_owned(),
            size: 40.0,
            color: Color::from_argb(0x80, 1, 2, 3),
            bold: true,
            italic: false,
            strikethrough: true,
        };

        let restyled = with_text_style(&original, style.clone());

        assert_eq!(text_style_of(&restyled), Some(style));
        assert_eq!(restyled.id, original.id);
    }

    #[test]
    fn with_text_style_keeps_the_font_for_a_blank_name() {
        let original = text(text_style("Consolas"));

        let restyled = with_text_style(&original, text_style("  "));

        assert_eq!(
            text_style_of(&restyled).map(|s| s.font),
            Some("Consolas".to_owned())
        );
    }

    // ------------------------------------------------------------ blur, number, magnifier ---

    #[test]
    fn with_blur_spec_changes_the_kind_and_strength() {
        let frame = Rect::new(0.0, 0.0, 40.0, 40.0);
        let original = blur(BlurKind::Gaussian, frame, 12.0);

        let mosaic = with_blur_spec(
            &original,
            BlurSpec {
                kind: BlurKind::Mosaic,
                strength: 20.0,
            },
        );

        assert_eq!(
            blur_spec_of(&mosaic),
            Some(BlurSpec {
                kind: BlurKind::Mosaic,
                strength: 20.0
            })
        );
        assert_eq!(frame_of(&mosaic), Some(frame));

        let gaussian = with_blur_spec(
            &mosaic,
            BlurSpec {
                kind: BlurKind::Gaussian,
                strength: 6.0,
            },
        );

        assert_eq!(blur_spec_of(&gaussian).map(|s| s.strength), Some(6.0));
    }

    #[test]
    fn number_with_spec_resizes_about_its_centre_and_recolours() {
        let marker = number_marker::create(
            NumberMarkerSpec {
                number: 3,
                diameter: 28.0,
                fill: RED,
            },
            Point::new(100.0, 50.0),
        );
        let spec = NumberMarkerSpec {
            number: 3,
            diameter: 40.0,
            fill: YELLOW,
        };

        let resized = number_marker::with_spec(&marker, spec);

        // Still centred on (100, 50).
        assert_eq!(frame_of(&resized), Some(Rect::new(80.0, 30.0, 40.0, 40.0)));
        assert_eq!(number_marker::spec_of(&resized), Some(spec));
        assert_eq!(number_marker::text_color_for(YELLOW), Color::BLACK); // black reads on yellow
    }

    #[test]
    fn with_magnify_style_keeps_its_source_and_changes_its_look() {
        let source = Rect::new(10.0, 10.0, 20.0, 20.0);
        let spec = MagnifySpec {
            source,
            shape: ShapeKind::Rectangle,
            zoom: 2.0,
            border_thickness: 3.0,
            border_color: RED,
            connector: true,
            shadow: true,
            smooth: true,
            include_annotations: true,
        };
        let selection = Rect::new(0.0, 0.0, 400.0, 300.0);
        let view_origin = magnify_geometry::place(&spec, selection);
        let original = Annotation::new(AnnotationKind::Magnify { view_origin, spec });

        let restyled = with_magnify_style(
            &original,
            MagnifySpec {
                source: Rect::default(),
                shape: ShapeKind::Ellipse,
                zoom: 4.0,
                border_color: BLUE,
                shadow: false,
                ..spec
            },
        );

        let now = magnify_spec_of(&restyled).expect("a magnifier");
        assert_eq!(now.source, source);
        assert_eq!(now.shape, ShapeKind::Ellipse);
        assert_eq!(now.zoom, 4.0);
        assert_eq!(now.border_color, BLUE);
        assert_eq!(magnify_geometry::view_size(&now).width, 80.0); // source × zoom
        // The view grew about its centre.
        let AnnotationKind::Magnify {
            view_origin: moved, ..
        } = restyled.kind
        else {
            panic!("not a magnifier");
        };
        assert_eq!(
            moved,
            Point::new(view_origin.x - 20.0, view_origin.y - 20.0)
        );
    }
}
