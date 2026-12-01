//! Duplicates a capture annotation for Ctrl+Shift+C / Ctrl+Shift+V and Ctrl+drag (C#
//! `AnnotationCloner.cs`): a new annotation of the same kind that looks the same, at the
//! original's place plus an offset, with a fresh id. A pasted image shares its pixels with
//! the original; the caller re-samples a blur or magnifier.

use crate::editor::annotation::{Annotation, AnnotationKind, MagnifySpec};
use crate::geom::Vector;

/// A copy of `annotation` moved by `offset`, with a fresh id. A magnifier's framed source
/// moves along with its view.
///
/// The C# version also took the region, for placing a new magnifier's view; it put the
/// copy's view back at the original's plus the offset straight after, so the region never
/// changed the result and is not needed here.
pub fn clone(annotation: &Annotation, offset: Vector) -> Annotation {
    let kind = match &annotation.kind {
        AnnotationKind::Magnify { view_origin, spec } => AnnotationKind::Magnify {
            view_origin: *view_origin + offset,
            spec: MagnifySpec {
                source: spec.source.offset_by(offset),
                ..*spec
            },
        },
        other => other.translated(offset),
    };
    Annotation::new(kind)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::color::Color;
    use crate::editor::annotation::{
        BlurSpec, LineStyle, NumberMarkerSpec, ShapeStyle, StrokeStyle, TextStyle,
    };
    use crate::editor::annotation_frames::frame_of;
    use crate::editor::annotation_styles::{
        blur_spec_of, line_geometry, line_style_of, magnify_spec_of, shape_style_of, text_style_of,
    };
    use crate::editor::number_marker;
    use crate::editor::tool_kind::{BlurKind, ShapeKind};
    use crate::geom::{Point, Rect, Size};
    use crate::image::BgraImage;
    use crate::rendering::magnify_geometry;

    // Ported from AnnotationClonerTests.cs, with model values in place of WPF elements.

    const REGION: Rect = Rect::new(0.0, 0.0, 600.0, 400.0);
    const OFFSET: Vector = Vector::new(10.0, 10.0);
    const RED: Color = Color::from_rgb(255, 0, 0);
    const BLUE: Color = Color::from_rgb(0, 0, 255);

    fn shape(kind: ShapeKind, frame: Rect, filled: bool, color: Color) -> Annotation {
        Annotation::new(AnnotationKind::Shape {
            frame,
            style: ShapeStyle {
                kind,
                filled,
                color,
                width: 3.0,
            },
        })
    }

    fn arrow() -> Annotation {
        Annotation::new(AnnotationKind::Line {
            points: vec![Point::new(10.0, 10.0), Point::new(90.0, 40.0)],
            style: LineStyle {
                color: RED,
                width: 3.0,
                arrow_start: false,
                arrow_end: true,
            },
        })
    }

    fn line_points(a: &Annotation) -> Vec<Point> {
        match &a.kind {
            AnnotationKind::Line { points, .. } => points.clone(),
            other => panic!("not a line: {other:?}"),
        }
    }

    #[test]
    fn clone_a_rectangle_copies_its_look_and_place_moved_by_the_offset() {
        // Arrange: placed at (12, 8) and moved by (2, 3).
        let original = shape(
            ShapeKind::RoundedRectangle,
            Rect::new(12.0, 8.0, 40.0, 30.0),
            false,
            RED,
        )
        .translated(Vector::new(2.0, 3.0));

        // Act
        let copy = clone(&original, OFFSET);

        // Assert
        assert_ne!(copy.id, original.id);
        assert_eq!(shape_style_of(&copy), shape_style_of(&original));
        assert_eq!(frame_of(&copy), Some(Rect::new(24.0, 21.0, 40.0, 30.0)));
        // The original stays where it was.
        assert_eq!(frame_of(&original), Some(Rect::new(14.0, 11.0, 40.0, 30.0)));
    }

    #[test]
    fn clone_an_ellipse_stays_an_ellipse() {
        let original = shape(
            ShapeKind::Ellipse,
            Rect::new(0.0, 0.0, 20.0, 20.0),
            true,
            BLUE,
        );

        let copy = clone(&original, OFFSET);

        let style = shape_style_of(&copy).expect("a shape");
        assert_eq!(style.kind, ShapeKind::Ellipse);
        assert_eq!(style.color, BLUE);
        assert_eq!(frame_of(&copy).map(|f| f.x), Some(10.0));
    }

    #[test]
    fn clone_a_line_draws_the_same_geometry_moved() {
        let original = arrow();

        let copy = clone(&original, OFFSET);

        let before = line_geometry(&original).expect("a line").bounds();
        let after = line_geometry(&copy).expect("a line").bounds();
        assert_eq!(after, before.offset_by(OFFSET));
        assert_eq!(line_style_of(&copy), line_style_of(&original));
    }

    #[test]
    fn clone_a_line_keeps_its_points_so_the_copy_can_be_edited_too() {
        let original = arrow();

        let copy = clone(&original, OFFSET);

        assert_eq!(
            line_points(&copy),
            vec![Point::new(20.0, 20.0), Point::new(100.0, 50.0)]
        );
    }

    #[test]
    fn clone_committed_text_copies_the_text_and_style() {
        let style = TextStyle {
            font: "Segoe UI".to_owned(),
            size: 24.0,
            color: RED,
            bold: true,
            italic: false,
            strikethrough: false,
        };
        let original = Annotation::new(AnnotationKind::Text {
            origin: Point::new(30.0, 40.0),
            text: "標註 note".to_owned(),
            style: style.clone(),
            size: Size::new(90.0, 32.0),
        });

        let copy = clone(&original, OFFSET);

        match &copy.kind {
            AnnotationKind::Text {
                origin, text, size, ..
            } => {
                assert_eq!(text, "標註 note");
                assert_eq!(*origin, Point::new(40.0, 50.0));
                assert_eq!(*size, Size::new(90.0, 32.0));
            }
            other => panic!("not text: {other:?}"),
        }
        assert_eq!(text_style_of(&copy), Some(style));
    }

    #[test]
    fn clone_a_sticker_shares_the_image() {
        let image = Arc::new(BgraImage::new(2, 2));
        let original = Annotation::new(AnnotationKind::Sticker {
            frame: Rect::new(0.0, 0.0, 50.0, 60.0),
            image: Arc::clone(&image),
        });

        let copy = clone(&original, OFFSET);

        match &copy.kind {
            AnnotationKind::Sticker {
                frame,
                image: copied,
            } => {
                assert!(Arc::ptr_eq(copied, &image));
                assert_eq!(*frame, Rect::new(10.0, 10.0, 50.0, 60.0));
            }
            other => panic!("not a sticker: {other:?}"),
        }
    }

    #[test]
    fn clone_a_blur_region_keeps_its_kind_strength_and_size() {
        let spec = BlurSpec {
            kind: BlurKind::Mosaic,
            strength: 12.0,
        };
        let original = Annotation::new(AnnotationKind::Blur {
            frame: Rect::new(5.0, 6.0, 50.0, 40.0),
            spec,
        });

        let copy = clone(&original, OFFSET);

        assert_eq!(blur_spec_of(&copy), Some(spec));
        assert_eq!(frame_of(&copy), Some(Rect::new(15.0, 16.0, 50.0, 40.0)));
    }

    #[test]
    fn clone_a_magnifier_moves_both_its_framed_source_and_its_view() {
        let spec = MagnifySpec {
            source: Rect::new(40.0, 60.0, 70.0, 34.0),
            shape: ShapeKind::Ellipse,
            zoom: 2.5,
            border_thickness: 3.0,
            border_color: RED,
            connector: true,
            shadow: false,
            smooth: true,
            include_annotations: true,
        };
        let view = magnify_geometry::place(&spec, REGION);
        let original = Annotation::new(AnnotationKind::Magnify {
            view_origin: view,
            spec,
        });

        let copy = clone(&original, OFFSET);

        let copied = magnify_spec_of(&copy).expect("a magnifier");
        assert_eq!(copied.source, Rect::new(50.0, 70.0, 70.0, 34.0));
        assert_eq!(
            copied,
            MagnifySpec {
                source: copied.source,
                ..spec
            }
        );
        match copy.kind {
            AnnotationKind::Magnify { view_origin, .. } => assert_eq!(view_origin, view + OFFSET),
            other => panic!("not a magnifier: {other:?}"),
        }
        assert_eq!(
            magnify_spec_of(&original).map(|s| s.source),
            Some(spec.source)
        );
    }

    #[test]
    fn clone_a_number_marker_keeps_its_number_and_look() {
        let spec = NumberMarkerSpec {
            number: 4,
            diameter: 28.0,
            fill: RED,
        };
        let original = number_marker::create(spec, Point::new(100.0, 50.0));

        let copy = clone(&original, OFFSET);

        assert_eq!(number_marker::spec_of(&copy), Some(spec));
        let (before, after) = (frame_of(&original).unwrap(), frame_of(&copy).unwrap());
        assert_eq!(after.x, before.x + 10.0);
        assert_eq!(after.y, before.y + 10.0);
    }

    #[test]
    fn clone_with_no_offset_lands_on_the_original() {
        let original = shape(
            ShapeKind::Rectangle,
            Rect::new(7.0, -4.0, 40.0, 30.0),
            false,
            RED,
        );

        let copy = clone(&original, Vector::ZERO);

        assert_eq!(copy.kind, original.kind);
        assert_ne!(copy.id, original.id);
    }

    #[test]
    fn clone_ink_moves_its_points() {
        // The C# overlay kept ink in an InkCanvas the cloner did not know; here a stroke is
        // an annotation like any other.
        let original = Annotation::new(AnnotationKind::Stroke {
            points: vec![Point::new(1.0, 2.0), Point::new(3.0, 4.0)],
            style: StrokeStyle {
                color: RED,
                width: 4.0,
                highlighter: false,
            },
        });

        let copy = clone(&original, OFFSET);

        assert_eq!(copy.bounds(), original.bounds().offset_by(OFFSET));
    }
}
