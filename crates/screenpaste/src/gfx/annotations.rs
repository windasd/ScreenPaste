//! Drawing the annotation model with Direct2D, for the overlay and for the exported image
//! alike, so what is copied is what was on screen.
//!
//! Coordinates are the capture's (overlay-local physical pixels, which index the
//! screenshot): annotations stay glued to the screenshot content when the region moves. The
//! export draws the same list with a translation to the region's origin.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::{Annotation, AnnotationId, AnnotationKind, MagnifySpec};
use screenpaste_core::editor::annotation_styles;
use screenpaste_core::editor::number_marker;
use screenpaste_core::editor::tool_kind::ShapeKind;
use screenpaste_core::geom::{PixelRect, Point, Rect, Vector};
use screenpaste_core::image::BgraImage;
use screenpaste_core::rendering::{blur, magnify_geometry};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ELLIPSE, D2D1_LAYER_OPTIONS_NONE,
    D2D1_LAYER_PARAMETERS, D2D1_ROUNDED_RECT, ID2D1Bitmap, ID2D1Geometry,
};
use windows_numerics::Matrix3x2;

use super::paint::{self, Font, Painter, layout_text};
use super::{bitmap_of, d2d, point_f, rect_f};

/// The pixels the annotations sample (C# `Compositor`'s layers): a blur blurs `source` (the
/// screenshot, or what lies beneath the blur layer, annotations included); a magnifier
/// enlarges `source_bitmap` (the bare screenshot), or `magnify_bitmap` (everything beneath the
/// magnifier layer, blurs included) when it includes the annotations.
pub struct Scene<'a> {
    pub source: &'a BgraImage,
    pub source_bitmap: &'a ID2D1Bitmap,
    pub magnify_bitmap: Option<&'a ID2D1Bitmap>,
    /// Changes whenever `source` does, so derived bitmaps (blurs) are made again.
    pub source_key: u64,
}

impl<'a> Scene<'a> {
    /// The bare screenshot, sampled by every annotation.
    pub fn bare(source: &'a BgraImage, source_bitmap: &'a ID2D1Bitmap) -> Scene<'a> {
        Scene {
            source,
            source_bitmap,
            magnify_bitmap: None,
            source_key: 0,
        }
    }
}

/// Bitmaps derived from annotations (blurred regions, stickers), uploaded once per render
/// target and recomputed when the annotation's look or place changes.
#[derive(Default)]
pub struct AnnotationCache {
    generation: u64,
    bitmaps: HashMap<AnnotationId, (u64, ID2D1Bitmap)>,
}

/// A hash of what a derived bitmap depends on.
fn content_key(kind: &AnnotationKind, source_key: u64) -> u64 {
    let mut h = DefaultHasher::new();
    match kind {
        AnnotationKind::Blur { frame, spec } => {
            format!("{frame:?}{spec:?}").hash(&mut h);
            source_key.hash(&mut h);
        }
        AnnotationKind::Sticker { image, .. } => {
            (std::sync::Arc::as_ptr(image) as usize).hash(&mut h);
        }
        _ => {}
    }
    h.finish()
}

impl AnnotationCache {
    /// Forget every bitmap (the render target changed or the capture restarted).
    pub fn clear(&mut self) {
        self.bitmaps.clear();
    }

    /// Drop bitmaps of annotations that are gone.
    pub fn retain(&mut self, live: &[Annotation]) {
        self.bitmaps
            .retain(|id, _| live.iter().any(|a| a.id == *id));
    }

    fn derived(
        &mut self,
        p: &Painter,
        a: &Annotation,
        source_key: u64,
        make: impl FnOnce() -> Option<BgraImage>,
    ) -> Option<ID2D1Bitmap> {
        let key = content_key(&a.kind, source_key);
        if let Some((k, bmp)) = self.bitmaps.get(&a.id) {
            if *k == key {
                return Some(bmp.clone());
            }
        }
        let bmp = bitmap_of(p.target(), &make()?).ok()?;
        self.bitmaps.insert(a.id, (key, bmp.clone()));
        Some(bmp)
    }

    /// Start a frame on the render target of `generation`: bitmaps of an older target go.
    pub fn begin(&mut self, generation: u64) {
        if generation != self.generation {
            self.bitmaps.clear();
            self.generation = generation;
        }
    }

    /// Draw `list` in order (later on top).
    pub fn draw_all(
        &mut self,
        p: &Painter,
        generation: u64,
        scene: &Scene<'_>,
        list: &[Annotation],
    ) {
        self.begin(generation);
        for a in list {
            self.draw(p, scene, a);
        }
    }

    /// Draw one annotation.
    pub fn draw(&mut self, p: &Painter, scene: &Scene<'_>, a: &Annotation) {
        match &a.kind {
            AnnotationKind::Stroke { points, style } => {
                if points.len() == 1 {
                    let r = style.width / 2.0;
                    p.fill_ellipse(
                        Rect::new(points[0].x - r, points[0].y - r, style.width, style.width),
                        style.color,
                    );
                } else if let Some(g) = paint::smooth_curve(points) {
                    p.stroke_geometry(&g.into(), style.color, style.width);
                }
            }
            AnnotationKind::Shape { frame, style } => draw_shape(
                p,
                *frame,
                style.kind,
                style.filled,
                style.color,
                style.width,
            ),
            AnnotationKind::Line { style, .. } => {
                if let Some(shape) = annotation_styles::line_geometry(a) {
                    if shape.line.len() >= 2 {
                        if let Some(g) = paint::polygon(&shape.line, false) {
                            p.stroke_geometry(&g.into(), style.color, style.width);
                        }
                    }
                    for head in &shape.heads {
                        if let Some(g) = paint::polygon(head, true) {
                            p.fill_geometry(&g.into(), style.color);
                        }
                    }
                }
            }
            AnnotationKind::Text {
                origin,
                text,
                style,
                ..
            } => {
                let font = Font {
                    family: &style.font,
                    size: style.size,
                    bold: style.bold,
                    italic: style.italic,
                    strikethrough: style.strikethrough,
                };
                if let Ok((layout, _)) = layout_text(text, &font) {
                    p.text_layout(&layout, *origin, style.color);
                }
            }
            AnnotationKind::Number { center, spec } => {
                let frame = number_marker::frame(*center, spec.diameter);
                p.fill_ellipse(frame, spec.fill);
                let font =
                    Font::ui(number_marker::font_size_for(spec.diameter, spec.number)).bold();
                p.text_centered(
                    &spec.number.to_string(),
                    frame,
                    &font,
                    number_marker::text_color_for(spec.fill),
                );
            }
            AnnotationKind::Sticker { frame, image } => {
                let image = image.clone();
                if let Some(bmp) = self.derived(p, a, 0, || Some((*image).clone())) {
                    p.bitmap(&bmp, *frame, None, 1.0, true);
                }
            }
            AnnotationKind::Blur { frame, spec } => {
                let area = PixelRect::rounded(frame);
                if area.is_empty() {
                    return;
                }
                let spec = *spec;
                if let Some(bmp) = self.derived(p, a, scene.source_key, || {
                    Some(blur::region(scene.source, area, spec))
                }) {
                    p.bitmap(&bmp, area.to_rect(), None, 1.0, true);
                }
            }
            AnnotationKind::Magnify { view_origin, spec } => {
                draw_magnifier(p, scene, *view_origin, spec)
            }
        }
    }
}

/// A rectangle, rounded rectangle or ellipse filling `frame`; an outline is drawn inside the
/// frame, as WPF strokes a shape.
pub fn draw_shape(
    p: &Painter,
    frame: Rect,
    kind: ShapeKind,
    filled: bool,
    color: Color,
    width: f64,
) {
    let inner = if filled {
        frame
    } else {
        frame.inflate(-width / 2.0, -width / 2.0)
    };
    if inner.is_empty() {
        return;
    }
    match (kind, filled) {
        (ShapeKind::Ellipse, true) => p.fill_ellipse(inner, color),
        (ShapeKind::Ellipse, false) => p.stroke_ellipse(inner, color, width),
        (ShapeKind::Rectangle, true) => p.fill_rect(inner, color),
        (ShapeKind::Rectangle, false) => p.stroke_rect(inner, color, width),
        (ShapeKind::RoundedRectangle, true) => p.fill_rounded(
            inner,
            annotation_styles::corner_radius(frame.width, frame.height),
            color,
        ),
        (ShapeKind::RoundedRectangle, false) => p.stroke_rounded(
            inner,
            annotation_styles::corner_radius(frame.width, frame.height),
            color,
            width,
        ),
    }
}

/// The geometry of a magnifier's shape over `r`.
fn shape_geometry(shape: ShapeKind, r: Rect) -> Option<ID2D1Geometry> {
    let f = d2d().ok()?;
    // SAFETY: plain factory calls with valid shapes.
    unsafe {
        match shape {
            ShapeKind::Rectangle => f.CreateRectangleGeometry(&rect_f(r)).ok().map(Into::into),
            ShapeKind::RoundedRectangle => {
                let radius = magnify_geometry::corner_radius(r.size()) as f32;
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect_f(r),
                    radiusX: radius,
                    radiusY: radius,
                };
                f.CreateRoundedRectangleGeometry(&rr).ok().map(Into::into)
            }
            ShapeKind::Ellipse => {
                let e = D2D1_ELLIPSE {
                    point: point_f(r.center()),
                    radiusX: (r.width / 2.0) as f32,
                    radiusY: (r.height / 2.0) as f32,
                };
                f.CreateEllipseGeometry(&e).ok().map(Into::into)
            }
        }
    }
}

/// A magnifier: the framed source and connector, a soft shadow, the enlarged pixels clipped
/// to its shape, and the border.
fn draw_magnifier(p: &Painter, scene: &Scene<'_>, view_origin: Point, spec: &MagnifySpec) {
    let view = magnify_geometry::view_rect(view_origin, spec);
    let deco = magnify_geometry::decoration(spec, view_origin);
    if spec.border_thickness > 0.0 {
        let src_geometry = shape_geometry(spec.shape, deco.source);
        if let Some(g) = &src_geometry {
            p.stroke_geometry(g, spec.border_color, deco.thickness);
        }
        if let Some((a, b)) = deco.connector {
            p.line(a, b, spec.border_color, deco.thickness);
        }
    }
    if spec.shadow {
        if let Some(g) = shape_geometry(spec.shape, view.offset_by(Vector::new(3.0, 4.0))) {
            p.fill_geometry(&g, Color::from_argb(0x40, 0, 0, 0));
        }
    }
    let Some(clip) = shape_geometry(spec.shape, view) else {
        return;
    };
    let src = magnify_geometry::sample_area(spec).to_rect();
    let source = match scene.magnify_bitmap {
        Some(composite) if spec.include_annotations => composite,
        _ => scene.source_bitmap,
    };
    let params = D2D1_LAYER_PARAMETERS {
        contentBounds: D2D_RECT_F {
            left: f32::MIN,
            top: f32::MIN,
            right: f32::MAX,
            bottom: f32::MAX,
        },
        geometricMask: std::mem::ManuallyDrop::new(Some(clip.clone())),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: 1.0,
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS_NONE,
    };
    // SAFETY: PushLayer/PopLayer pair around the clipped drawing on the caller's frame; the
    // ManuallyDrop fields are released right after.
    unsafe {
        p.target().PushLayer(&params, None);
        p.fill_rect(view, Color::BLACK);
        p.bitmap(source, view, Some(src), 1.0, spec.smooth);
        p.target().PopLayer();
        drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
        drop(std::mem::ManuallyDrop::into_inner(params.opacityBrush));
    }
    if let Some(outline) = magnify_geometry::outline(spec, view_origin) {
        match spec.shape {
            ShapeKind::Ellipse => {
                p.stroke_ellipse(outline.frame, spec.border_color, outline.thickness)
            }
            ShapeKind::Rectangle => {
                p.stroke_rect(outline.frame, spec.border_color, outline.thickness)
            }
            ShapeKind::RoundedRectangle => p.stroke_rounded(
                outline.frame,
                outline.corner_radius,
                spec.border_color,
                outline.thickness,
            ),
        }
    }
}
