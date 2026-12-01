//! The capture's annotations as data.
//!
//! The C# overlay kept each annotation as a WPF element in a Canvas host (a `Rectangle`, a
//! `Path` with a `LineSpec` on its `Tag`, a read-only `TextBox` ...) and an InkCanvas for
//! pen strokes, moved by a `TranslateTransform`. Here an annotation is a plain value: its
//! geometry in region-local pixels (the selected area's top-left is the origin) plus its
//! look. Moving one translates its geometry, so there is no separate offset. The overlay
//! keeps them in a `Vec<Annotation>` in z-order (last drawn on top) and renders them with
//! Direct2D; everything here is pure and unit tested.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::color::Color;
use crate::editor::tool_kind::{BlurKind, ShapeKind, ToolKind};
use crate::geom::{Point, Rect, Size, Vector};
use crate::image::BgraImage;

/// A stable identity for selection and undo, unique within the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnnotationId(u64);

impl AnnotationId {
    /// A fresh id.
    pub fn next() -> AnnotationId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        AnnotationId(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

/// How a marker-pen or highlighter stroke looks. The colour carries the opacity in its
/// alpha (C# `DrawingAttributes.Color` = colour with alpha `opacity * 255`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle {
    pub color: Color,
    pub width: f64,
    /// Drawn as one translucent layer under the other ink, as WPF's `IsHighlighter`.
    pub highlighter: bool,
}

/// How a rectangle or ellipse annotation looks. A filled one keeps its width too, for when
/// it is made an outline again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeStyle {
    pub kind: ShapeKind,
    pub filled: bool,
    pub color: Color,
    pub width: f64,
}

/// How a line or arrow annotation looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineStyle {
    pub color: Color,
    pub width: f64,
    pub arrow_start: bool,
    pub arrow_end: bool,
}

/// How a text annotation looks.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub font: String,
    pub size: f64,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

/// What a number marker shows and how big it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberMarkerSpec {
    pub number: i32,
    pub diameter: f64,
    pub fill: Color,
}

/// A blur region's kind and strength (Gaussian radius, or mosaic block size in px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurSpec {
    pub kind: BlurKind,
    pub strength: f64,
}

/// How a magnifier ("局部放大") was drawn. `source` is the framed area in region-local
/// pixels: the annotation keeps showing that area wherever its enlarged view is dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MagnifySpec {
    pub source: Rect,
    pub shape: ShapeKind,
    pub zoom: f64,
    pub border_thickness: f64,
    pub border_color: Color,
    pub connector: bool,
    pub shadow: bool,
    pub smooth: bool,
    pub include_annotations: bool,
}

impl MagnifySpec {
    /// The enlarged view's size: the source at the zoom, rounded, never under the minimum
    /// side (`magnify_geometry::view_size`, the C# rule).
    pub fn view_size(&self) -> Size {
        crate::rendering::magnify_geometry::view_size(self)
    }
}

/// One annotation's geometry and look.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationKind {
    /// Marker pen or highlighter ink, through `points` (smoothed when drawn).
    Stroke {
        points: Vec<Point>,
        style: StrokeStyle,
    },
    /// A rectangle, rounded rectangle or ellipse filling `frame`.
    Shape { frame: Rect, style: ShapeStyle },
    /// A line or line strip through `points` (at least two), arrowheads per its style.
    Line {
        points: Vec<Point>,
        style: LineStyle,
    },
    /// Committed text with its box's top-left at `origin`. `size` is the laid-out box, set
    /// by the renderer (it depends on the font), so frames and hit tests can use it.
    Text {
        origin: Point,
        text: String,
        style: TextStyle,
        size: Size,
    },
    /// A filled circle centred on `center` with its number in the middle.
    Number {
        center: Point,
        spec: NumberMarkerSpec,
    },
    /// A pasted image stretched over `frame`.
    Sticker { frame: Rect, image: Arc<BgraImage> },
    /// A Gaussian or mosaic blur of the pixels under `frame`.
    Blur { frame: Rect, spec: BlurSpec },
    /// The enlarged view at `view_origin` of the pixels under `spec.source`.
    Magnify {
        view_origin: Point,
        spec: MagnifySpec,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub id: AnnotationId,
    pub kind: AnnotationKind,
}

impl Annotation {
    /// A new annotation with a fresh id.
    pub fn new(kind: AnnotationKind) -> Annotation {
        Annotation {
            id: AnnotationId::next(),
            kind,
        }
    }

    /// The tool whose toolbar options edit this annotation, or `None` for one the toolbar
    /// does not edit (C# `AnnotationStyles.ToolOf`; ink is edited by neither).
    pub fn tool(&self) -> Option<ToolKind> {
        match &self.kind {
            AnnotationKind::Stroke { .. } => None,
            AnnotationKind::Shape { .. } => Some(ToolKind::Shape),
            AnnotationKind::Line { .. } => Some(ToolKind::Line),
            AnnotationKind::Text { .. } => Some(ToolKind::Text),
            AnnotationKind::Number { .. } => Some(ToolKind::Number),
            AnnotationKind::Sticker { .. } => Some(ToolKind::Sticker),
            AnnotationKind::Blur { .. } => Some(ToolKind::Blur),
            AnnotationKind::Magnify { .. } => Some(ToolKind::Magnify),
        }
    }

    /// The area the annotation covers, for selection boxes, hit tests and repaint:
    /// strokes and lines grown by half their width, a magnifier's enlarged view only
    /// (its source frame and connector are decoration).
    pub fn bounds(&self) -> Rect {
        match &self.kind {
            AnnotationKind::Stroke { points, style } => {
                points_bounds(points).inflate(style.width / 2.0, style.width / 2.0)
            }
            AnnotationKind::Line { points, style } => {
                // Arrowheads reach a few widths past the ends.
                let grow = if style.arrow_start || style.arrow_end {
                    style.width * 3.0 + 4.0
                } else {
                    style.width / 2.0
                };
                points_bounds(points).inflate(grow, grow)
            }
            AnnotationKind::Shape { frame, .. }
            | AnnotationKind::Sticker { frame, .. }
            | AnnotationKind::Blur { frame, .. } => *frame,
            AnnotationKind::Text { origin, size, .. } => Rect::from_origin_size(*origin, *size),
            AnnotationKind::Number { center, spec } => Rect::new(
                center.x - spec.diameter / 2.0,
                center.y - spec.diameter / 2.0,
                spec.diameter,
                spec.diameter,
            ),
            AnnotationKind::Magnify { view_origin, spec } => {
                Rect::from_origin_size(*view_origin, spec.view_size())
            }
        }
    }

    /// The same annotation moved by `v`. A magnifier's view moves; its source stays (the
    /// C# overlay moved only the enlarged view).
    pub fn translated(&self, v: Vector) -> Annotation {
        Annotation {
            id: self.id,
            kind: self.kind.translated(v),
        }
    }

    /// A copy with a fresh id (duplicate, paste).
    pub fn duplicated(&self) -> Annotation {
        Annotation::new(self.kind.clone())
    }
}

impl AnnotationKind {
    /// The geometry moved by `v` (see [`Annotation::translated`]).
    pub fn translated(&self, v: Vector) -> AnnotationKind {
        let mut k = self.clone();
        match &mut k {
            AnnotationKind::Stroke { points, .. } | AnnotationKind::Line { points, .. } => {
                points.iter_mut().for_each(|p| *p += v);
            }
            AnnotationKind::Shape { frame, .. }
            | AnnotationKind::Sticker { frame, .. }
            | AnnotationKind::Blur { frame, .. } => *frame = frame.offset_by(v),
            AnnotationKind::Text { origin, .. } => *origin += v,
            AnnotationKind::Number { center, .. } => *center += v,
            AnnotationKind::Magnify { view_origin, .. } => *view_origin += v,
        }
        k
    }
}

/// The bounds of a list of points ([`Rect::EMPTY`] for none).
pub fn points_bounds(points: &[Point]) -> Rect {
    points.iter().fold(Rect::EMPTY, |r, p| r.union_point(*p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::from_rgb(255, 59, 48)
    }

    #[test]
    fn ids_are_unique() {
        assert_ne!(AnnotationId::next(), AnnotationId::next());
    }

    #[test]
    fn stroke_bounds_include_half_the_width() {
        let a = Annotation::new(AnnotationKind::Stroke {
            points: vec![Point::new(10.0, 10.0), Point::new(20.0, 30.0)],
            style: StrokeStyle {
                color: red(),
                width: 4.0,
                highlighter: false,
            },
        });
        assert_eq!(a.bounds(), Rect::new(8.0, 8.0, 14.0, 24.0));
        assert_eq!(a.tool(), None);
    }

    #[test]
    fn translate_moves_geometry_and_keeps_the_id() {
        let a = Annotation::new(AnnotationKind::Shape {
            frame: Rect::new(0.0, 0.0, 10.0, 10.0),
            style: ShapeStyle {
                kind: ShapeKind::Rectangle,
                filled: false,
                color: red(),
                width: 3.0,
            },
        });
        let b = a.translated(Vector::new(5.0, -2.0));
        assert_eq!(b.id, a.id);
        assert_eq!(b.bounds(), Rect::new(5.0, -2.0, 10.0, 10.0));
        assert_ne!(a.duplicated().id, a.id);
    }

    #[test]
    fn magnifier_moves_its_view_not_its_source() {
        let spec = MagnifySpec {
            source: Rect::new(0.0, 0.0, 10.0, 20.0),
            shape: ShapeKind::RoundedRectangle,
            zoom: 2.0,
            border_thickness: 3.0,
            border_color: red(),
            connector: true,
            shadow: true,
            smooth: true,
            include_annotations: true,
        };
        let a = Annotation::new(AnnotationKind::Magnify {
            view_origin: Point::new(50.0, 0.0),
            spec,
        });
        assert_eq!(a.bounds(), Rect::new(50.0, 0.0, 20.0, 40.0));
        match a.translated(Vector::new(1.0, 1.0)).kind {
            AnnotationKind::Magnify {
                view_origin,
                spec: moved,
            } => {
                assert_eq!(view_origin, Point::new(51.0, 1.0));
                assert_eq!(moved.source, spec.source);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn number_bounds_are_centred() {
        let a = Annotation::new(AnnotationKind::Number {
            center: Point::new(10.0, 10.0),
            spec: NumberMarkerSpec {
                number: 1,
                diameter: 20.0,
                fill: red(),
            },
        });
        assert_eq!(a.bounds(), Rect::new(0.0, 0.0, 20.0, 20.0));
        assert_eq!(a.tool(), Some(ToolKind::Number));
    }
}
