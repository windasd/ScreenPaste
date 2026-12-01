//! Resizing an annotation after it was drawn (C# `AnnotationFrames.cs`). Rectangles and
//! ellipses, blurs, pasted images and number markers have a box with 8 handles
//! ([`crate::editor::handle_geometry`]): [`frame_of`] is where it shows, [`resize`] what a
//! handle drag makes of it, [`with_frame`] puts it there. A pasted image and a number marker
//! keep their shape. A line has a handle on each of its points instead ([`with_point`]).
//! Text is sized by its font. Pure, so it is unit tested.

use crate::editor::annotation::{Annotation, AnnotationKind, NumberMarkerSpec};
use crate::editor::handle_geometry;
use crate::editor::number_marker;
use crate::geom::{Point, Rect, Vector};

/// Far enough that a handle drag never meets it: an annotation may sit partly off the region.
const UNBOUNDED: Rect = Rect::new(-1e6, -1e6, 2e6, 2e6);

/// Whether `annotation` is resized by the handles of its box.
pub fn is_resizable(annotation: &Annotation) -> bool {
    matches!(
        annotation.kind,
        AnnotationKind::Shape { .. }
            | AnnotationKind::Sticker { .. }
            | AnnotationKind::Blur { .. }
            | AnnotationKind::Number { .. }
    )
}

/// Whether a handle drag keeps its shape whatever the handle: a pasted image, and a number
/// marker, which stays round. (Shift keeps any box's shape.)
pub fn keeps_aspect(annotation: &Annotation) -> bool {
    matches!(
        annotation.kind,
        AnnotationKind::Sticker { .. } | AnnotationKind::Number { .. }
    )
}

/// Where the box shows, or `None` for an annotation without one (ink, a line, text, a
/// magnifier).
pub fn frame_of(annotation: &Annotation) -> Option<Rect> {
    match &annotation.kind {
        AnnotationKind::Shape { frame, .. }
        | AnnotationKind::Sticker { frame, .. }
        | AnnotationKind::Blur { frame, .. } => Some(*frame),
        AnnotationKind::Number { center, spec } => {
            Some(number_marker::frame(*center, spec.diameter))
        }
        AnnotationKind::Stroke { .. }
        | AnnotationKind::Line { .. }
        | AnnotationKind::Text { .. }
        | AnnotationKind::Magnify { .. } => None,
    }
}

/// The annotation with its box at `frame`: a number marker's circle takes the shorter side
/// from the frame's top-left. (A rounded rectangle's corners follow its size when drawn.)
/// An annotation without a box comes back unchanged.
pub fn with_frame(annotation: &Annotation, frame: Rect) -> Annotation {
    let kind = match &annotation.kind {
        AnnotationKind::Shape { style, .. } => AnnotationKind::Shape {
            frame,
            style: *style,
        },
        AnnotationKind::Sticker { image, .. } => AnnotationKind::Sticker {
            frame,
            image: image.clone(),
        },
        AnnotationKind::Blur { spec, .. } => AnnotationKind::Blur { frame, spec: *spec },
        AnnotationKind::Number { spec, .. } => {
            let diameter = frame.width.min(frame.height);
            AnnotationKind::Number {
                center: Point::new(frame.x + diameter / 2.0, frame.y + diameter / 2.0),
                spec: NumberMarkerSpec { diameter, ..*spec },
            }
        }
        other => other.clone(),
    };
    Annotation {
        id: annotation.id,
        kind,
    }
}

/// `start` after dragging handle `handle` by `drag`: free, or keeping its shape; never
/// smaller than `min_size` on a side nor, keeping its corner opposite the handle, larger
/// than `max_size` (`f64::INFINITY` for no limit).
pub fn resize(
    start: Rect,
    handle: usize,
    drag: Vector,
    keep_aspect: bool,
    min_size: f64,
    max_size: f64,
) -> Rect {
    let r = if keep_aspect {
        handle_geometry::drag_edges_aspect(start, handle, drag.x, drag.y, min_size)
    } else {
        handle_geometry::drag_edges(start, handle, drag.x, drag.y, min_size, UNBOUNDED)
    };
    let longer = r.width.max(r.height);
    if longer <= max_size {
        return r;
    }
    let scale = max_size / longer;
    handle_geometry::resize_anchored(start, handle, r.width * scale, r.height * scale)
}

/// `points` with the one at `index` moved to `point`, as a new list (unchanged when there is
/// no point at `index`).
pub fn with_point(points: &[Point], index: usize, point: Point) -> Vec<Point> {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| if i == index { point } else { *p })
        .collect()
}

/// A line with its point at `index` moved to `point` (see [`with_point`]); any other
/// annotation unchanged.
pub fn with_line_point(annotation: &Annotation, index: usize, point: Point) -> Annotation {
    match &annotation.kind {
        AnnotationKind::Line { points, style } => Annotation {
            id: annotation.id,
            kind: AnnotationKind::Line {
                points: with_point(points, index, point),
                style: *style,
            },
        },
        _ => annotation.clone(),
    }
}

/// The point a line's point at `index` snaps about (Shift): the one before it, or the second
/// for the first. `None` for an empty list or an index past its end.
pub fn neighbour(points: &[Point], index: usize) -> Option<Point> {
    let at = if index > 0 {
        index - 1
    } else {
        1.min(points.len().saturating_sub(1))
    };
    points.get(at).copied()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::color::Color;
    use crate::editor::annotation::{
        BlurSpec, LineStyle, MagnifySpec, ShapeStyle, StrokeStyle, TextStyle,
    };
    use crate::editor::annotation_styles::corner_radius;
    use crate::editor::handle_geometry::{E, NW, SE};
    use crate::editor::tool_kind::{BlurKind, ShapeKind};
    use crate::geom::Size;
    use crate::image::BgraImage;

    // Ported from AnnotationFramesTests.cs, with model values in place of WPF elements.

    const RED: Color = Color::from_rgb(255, 0, 0);

    fn shape(kind: ShapeKind, frame: Rect) -> Annotation {
        Annotation::new(AnnotationKind::Shape {
            frame,
            style: ShapeStyle {
                kind,
                filled: false,
                color: RED,
                width: 3.0,
            },
        })
    }

    fn number(n: i32, diameter: f64, center: Point) -> Annotation {
        number_marker::create(
            NumberMarkerSpec {
                number: n,
                diameter,
                fill: RED,
            },
            center,
        )
    }

    fn text() -> Annotation {
        Annotation::new(AnnotationKind::Text {
            origin: Point::ORIGIN,
            text: "note".to_owned(),
            style: TextStyle {
                font: "Segoe UI".to_owned(),
                size: 24.0,
                color: RED,
                bold: false,
                italic: false,
                strikethrough: false,
            },
            size: Size::new(40.0, 30.0),
        })
    }

    fn line() -> Annotation {
        Annotation::new(AnnotationKind::Line {
            points: vec![Point::ORIGIN, Point::new(5.0, 5.0)],
            style: LineStyle {
                color: RED,
                width: 3.0,
                arrow_start: false,
                arrow_end: true,
            },
        })
    }

    #[test]
    fn is_resizable_by_its_box_shapes_blurs_images_and_number_markers() {
        let frame = Rect::new(0.0, 0.0, 20.0, 20.0);
        let blur = Annotation::new(AnnotationKind::Blur {
            frame,
            spec: BlurSpec {
                kind: BlurKind::Mosaic,
                strength: 8.0,
            },
        });
        let sticker = Annotation::new(AnnotationKind::Sticker {
            frame,
            image: Arc::new(BgraImage::new(2, 2)),
        });
        let ink = Annotation::new(AnnotationKind::Stroke {
            points: vec![Point::ORIGIN],
            style: StrokeStyle {
                color: RED,
                width: 4.0,
                highlighter: false,
            },
        });
        let magnifier = Annotation::new(AnnotationKind::Magnify {
            view_origin: Point::ORIGIN,
            spec: MagnifySpec {
                source: frame,
                shape: ShapeKind::Rectangle,
                zoom: 2.0,
                border_thickness: 3.0,
                border_color: RED,
                connector: true,
                shadow: true,
                smooth: true,
                include_annotations: true,
            },
        });

        assert!(is_resizable(&shape(ShapeKind::Rectangle, frame)));
        assert!(is_resizable(&shape(ShapeKind::Ellipse, frame)));
        assert!(is_resizable(&blur));
        assert!(is_resizable(&sticker));
        assert!(is_resizable(&number(1, 28.0, Point::ORIGIN)));
        assert!(!is_resizable(&text())); // text is sized by its font
        assert!(!is_resizable(&line())); // a line moves its ends instead
        assert!(!is_resizable(&ink));
        assert!(!is_resizable(&magnifier));
        assert!(keeps_aspect(&sticker));
        assert!(keeps_aspect(&number(1, 28.0, Point::ORIGIN)));
        assert!(!keeps_aspect(&shape(ShapeKind::Rectangle, frame)));
    }

    #[test]
    fn frame_of_is_where_it_shows_its_move_included() {
        // A move translates the geometry, so the frame already includes it.
        let moved = shape(ShapeKind::Rectangle, Rect::new(10.0, 20.0, 60.0, 30.0))
            .translated(Vector::new(5.0, -4.0));

        assert_eq!(frame_of(&moved), Some(Rect::new(15.0, 16.0, 60.0, 30.0)));
        assert_eq!(frame_of(&text()), None);
    }

    #[test]
    fn with_frame_places_it_there_keeping_its_identity() {
        let rounded = shape(
            ShapeKind::RoundedRectangle,
            Rect::new(15.0, 16.0, 60.0, 30.0),
        );

        let placed = with_frame(&rounded, Rect::new(0.0, 0.0, 90.0, 45.0));

        assert_eq!(frame_of(&placed), Some(Rect::new(0.0, 0.0, 90.0, 45.0)));
        assert_eq!(placed.id, rounded.id);
        // A rounded rectangle's corners follow its size: derived when drawn.
        assert_eq!(corner_radius(90.0, 45.0), 15.0);
    }

    #[test]
    fn with_frame_a_number_marker_resizes_its_circle() {
        let marker = number(4, 28.0, Point::new(50.0, 50.0));

        let resized = with_frame(&marker, Rect::new(30.0, 30.0, 40.0, 40.0));

        assert_eq!(
            number_marker::spec_of(&resized).map(|s| s.diameter),
            Some(40.0)
        );
        assert_eq!(frame_of(&resized), Some(Rect::new(30.0, 30.0, 40.0, 40.0)));
    }

    #[test]
    fn resize_a_corner_handle_moves_its_corner() {
        let start = Rect::new(10.0, 10.0, 60.0, 30.0);
        let free = |handle, dx, dy| {
            resize(
                start,
                handle,
                Vector::new(dx, dy),
                false,
                4.0,
                f64::INFINITY,
            )
        };

        assert_eq!(free(SE, 20.0, 20.0), Rect::new(10.0, 10.0, 80.0, 50.0));
        assert_eq!(free(NW, -10.0, -5.0), Rect::new(0.0, 5.0, 70.0, 35.0));
        assert_eq!(free(E, -100.0, 0.0), Rect::new(10.0, 10.0, 4.0, 30.0));
    }

    #[test]
    fn resize_keeping_aspect_scales_both_sides() {
        let start = Rect::new(10.0, 10.0, 60.0, 30.0);

        let r = resize(start, SE, Vector::new(60.0, 0.0), true, 4.0, f64::INFINITY);

        assert_eq!(r, Rect::new(10.0, 10.0, 120.0, 60.0));
    }

    #[test]
    fn resize_with_a_maximum_stops_there_at_the_anchored_corner() {
        let start = Rect::new(10.0, 10.0, 40.0, 40.0);

        let r = resize(start, NW, Vector::new(-100.0, -100.0), true, 16.0, 64.0);

        assert_eq!(r, Rect::new(-14.0, -14.0, 64.0, 64.0)); // the SE corner stays at (50, 50)
    }

    #[test]
    fn with_point_moves_one_point_leaving_the_original() {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 50.0),
        ];

        let moved = with_point(&points, 1, Point::new(60.0, 10.0));

        assert_eq!(
            moved,
            vec![
                Point::new(0.0, 0.0),
                Point::new(60.0, 10.0),
                Point::new(50.0, 50.0)
            ]
        );
        assert_eq!(points[1], Point::new(50.0, 0.0));
    }

    #[test]
    fn with_line_point_moves_a_lines_point_keeping_its_identity() {
        let original = line();

        let moved = with_line_point(&original, 1, Point::new(9.0, 1.0));

        assert_eq!(moved.id, original.id);
        match moved.kind {
            AnnotationKind::Line { points, .. } => {
                assert_eq!(points, vec![Point::ORIGIN, Point::new(9.0, 1.0)]);
            }
            other => panic!("not a line: {other:?}"),
        }
    }

    #[test]
    fn neighbour_is_the_point_before_or_after_for_the_first() {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(50.0, 50.0),
        ];

        assert_eq!(neighbour(&points, 0), Some(Point::new(50.0, 0.0)));
        assert_eq!(neighbour(&points, 1), Some(Point::new(0.0, 0.0)));
        assert_eq!(neighbour(&points, 2), Some(Point::new(50.0, 0.0)));
        assert_eq!(neighbour(&[], 0), None);
    }
}
