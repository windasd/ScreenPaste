//! The capture's result (C# `Rendering/Compositor.cs`): the region's pixels, with the captured
//! pointer when it is shown and every annotation drawn in, rendered off screen by the same
//! annotation renderer the overlay uses. As the C# layers did, a blur blurs what lies beneath
//! it (annotations included), and a magnifier that includes the annotations enlarges
//! everything beneath it, blurs included; the overlay keeps those composites
//! ([`Sampled`]) until the next edit.

use std::sync::Arc;

use screenpaste_core::editor::annotation::{Annotation, AnnotationKind};
use screenpaste_core::geom::{Matrix, PixelRect, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::rendering::compositor::{self, CursorLayer};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, ID2D1Bitmap,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand};
use windows::core::Result;

use super::Overlay;
use super::editor::layer_of;
use crate::app;
use crate::gfx::annotations::{AnnotationCache, Scene};
use crate::gfx::paint::Painter;
use crate::gfx::{bitmap_of, d2d, wic};

/// The C# blur and magnifier hosts' layers.
const BLUR_LAYER: u8 = 4;
const MAGNIFY_LAYER: u8 = 5;

/// The annotations split by what they sample: those beneath the blur layer, the blurs, the
/// magnifiers.
fn split(annotations: &[Annotation]) -> [Vec<Annotation>; 3] {
    let mut layers: [Vec<Annotation>; 3] = Default::default();
    for a in annotations {
        let i = match layer_of(a) {
            BLUR_LAYER => 1,
            MAGNIFY_LAYER => 2,
            _ => 0,
        };
        layers[i].push(a.clone());
    }
    layers
}

/// `region` of `shot` with the pointer (when given) and `annotations` drawn over it, as one
/// opaque image.
pub(super) fn compose(
    shot: &BgraImage,
    region: Rect,
    annotations: &[Annotation],
    cursor: Option<&CursorLayer>,
) -> Result<BgraImage> {
    let area = PixelRect::rounded(&region);
    let base = compositor::crop_region(shot, area, cursor);
    if annotations.is_empty() {
        return Ok(base); // nothing drawn: the pixels as captured
    }
    let [below, blurs, magnifiers] = split(annotations);
    let mut img = render_over(&base, area, &below, shot, None)?;
    if !blurs.is_empty() {
        let beneath = compositor::paste_region(shot, &img, area);
        img = render_over(&img, area, &blurs, &beneath, None)?;
    }
    if !magnifiers.is_empty() {
        let bare = compositor::paste_region(shot, &base, area);
        let composite = compositor::paste_region(shot, &img, area);
        img = render_over(&img, area, &magnifiers, &bare, Some(&composite))?;
    }
    img.make_opaque();
    Ok(img)
}

/// `list` drawn over `base` (the region's pixels so far, at `area`), off screen. Blurs sample
/// `source`; magnifiers enlarge `source`, or `magnify` when they include the annotations.
fn render_over(
    base: &BgraImage,
    area: PixelRect,
    list: &[Annotation],
    source: &BgraImage,
    magnify: Option<&BgraImage>,
) -> Result<BgraImage> {
    if list.is_empty() {
        return Ok(base.clone());
    }
    let (w, h) = (base.width().max(1), base.height().max(1));
    let magnifies = list
        .iter()
        .any(|a| matches!(a.kind, AnnotationKind::Magnify { .. }));
    // SAFETY: a WIC-backed render target drawn once and read back; every object lives in
    // this function.
    unsafe {
        let bitmap =
            wic()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = d2d()?.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        let painter = Painter::new(&target)?;
        let base_bitmap = bitmap_of(&target, base)?;
        // Only a magnifier draws from the full-size sources; the rest need no upload.
        let source_bitmap = if magnifies {
            bitmap_of(&target, source)?
        } else {
            base_bitmap.clone()
        };
        let magnify_bitmap: Option<ID2D1Bitmap> = match magnify {
            Some(m) if magnifies => Some(bitmap_of(&target, m)?),
            _ => None,
        };

        target.BeginDraw();
        painter.set_transform(&Matrix::translation(-area.x as f64, -area.y as f64));
        let at = Rect::new(area.x as f64, area.y as f64, w as f64, h as f64);
        painter.bitmap(&base_bitmap, at, None, 1.0, false);
        let scene = Scene {
            source,
            source_bitmap: &source_bitmap,
            magnify_bitmap: magnify_bitmap.as_ref(),
            source_key: 0,
        };
        AnnotationCache::default().draw_all(&painter, 0, &scene, list);
        target.EndDraw(None, None)?;

        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)
    }
}

/// What the overlay's blurs and magnifiers sample, made again after each edit.
pub(super) struct Sampled {
    /// What it was made from: the history version, the region, the pointer shown, the
    /// backdrop.
    key: (u64, PixelRect, bool, usize),
    /// The screenshot with everything beneath the blur layer (what blurs blur).
    pub below: Arc<BgraImage>,
    /// The screenshot with everything beneath the magnifier layer, blurs included (what a
    /// magnifier that includes the annotations enlarges), and its bitmap on the overlay's
    /// render target.
    pub with_blur: Option<Arc<BgraImage>>,
    pub bitmap: Option<(u64, ID2D1Bitmap)>,
}

impl Sampled {
    pub fn key(&self) -> u64 {
        self.key.0
    }
}

impl Overlay {
    /// The area with every annotation, and `cursor` when given.
    pub(super) fn compose_region(&self, cursor: Option<CursorLayer>) -> Option<BgraImage> {
        if self.selection.is_empty() {
            return None;
        }
        match compose(
            &self.shot,
            self.selection,
            &self.editor.doc.list,
            cursor.as_ref(),
        ) {
            Ok(img) => Some(img),
            Err(e) => {
                // Never export the area without its annotations: the capture stays open.
                let text = format!("composing the capture failed: {}", e.message());
                app::log_error(&text);
                app::post(app::AppCommand::Balloon {
                    text,
                    icon: crate::win::tray::BalloonIcon::Error,
                });
                None
            }
        }
    }

    /// The final image: the text and line strip finished, every annotation and the pointer
    /// (when shown) drawn in.
    pub(super) fn flatten(&mut self) -> Option<BgraImage> {
        self.editor.commit_text();
        self.editor.finish_strip();
        self.compose_region(self.shown_cursor())
    }

    /// The composites the blurs and magnifiers sample, made again when the annotations,
    /// the region, the pointer or the backdrop changed; `None` when nothing samples them.
    pub(super) fn sampled(&mut self) -> Option<&mut Sampled> {
        let list = &self.editor.doc.list;
        let has_blur = list.iter().any(|a| layer_of(a) == BLUR_LAYER);
        let has_magnifier = list.iter().any(
            |a| matches!(&a.kind, AnnotationKind::Magnify { spec, .. } if spec.include_annotations),
        );
        if !has_blur && !has_magnifier {
            self.sampled = None;
            return None;
        }
        let area = PixelRect::rounded(&self.selection);
        let key = (
            self.editor.history.version(),
            area,
            self.show_cursor,
            Arc::as_ptr(&self.shot) as usize,
        );
        let fresh = self
            .sampled
            .as_ref()
            .is_some_and(|s| s.key == key && (s.with_blur.is_some() || !has_magnifier));
        if !fresh {
            // When sampling fails the blurs and magnifiers fall back to the bare screenshot,
            // kept for this key so a failure is not retried on every paint.
            let made = self.sample(key, area, has_magnifier);
            self.sampled = made.or_else(|| {
                Some(Sampled {
                    key,
                    below: self.shot.clone(),
                    with_blur: has_magnifier.then(|| self.shot.clone()),
                    bitmap: None,
                })
            });
        }
        self.sampled.as_mut()
    }

    fn sample(
        &self,
        key: (u64, PixelRect, bool, usize),
        area: PixelRect,
        with_blur: bool,
    ) -> Option<Sampled> {
        let cursor = self.shown_cursor();
        let base = compositor::crop_region(&self.shot, area, cursor.as_ref());
        let [below, blurs, _] = split(&self.editor.doc.list);
        let made = (|| -> Result<Sampled> {
            let below_img = render_over(&base, area, &below, &self.shot, None)?;
            let below_full = Arc::new(compositor::paste_region(&self.shot, &below_img, area));
            let blurred = if with_blur {
                let img = render_over(&below_img, area, &blurs, &below_full, None)?;
                Some(Arc::new(compositor::paste_region(&self.shot, &img, area)))
            } else {
                None
            };
            Ok(Sampled {
                key,
                below: below_full,
                with_blur: blurred,
                bitmap: None,
            })
        })();
        made.inspect_err(|e| {
            app::log_error(&format!("sampling the annotations failed: {}", e.message()));
        })
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::color::Color;
    use screenpaste_core::editor::annotation::{BlurSpec, ShapeStyle};
    use screenpaste_core::editor::tool_kind::{BlurKind, ShapeKind};

    #[test]
    fn the_layers_split_by_what_they_sample() {
        let frame = Rect::new(0.0, 0.0, 10.0, 10.0);
        let shape = Annotation::new(AnnotationKind::Shape {
            frame,
            style: ShapeStyle {
                kind: ShapeKind::Rectangle,
                filled: false,
                color: Color::BLACK,
                width: 1.0,
            },
        });
        let blur = Annotation::new(AnnotationKind::Blur {
            frame,
            spec: BlurSpec {
                kind: BlurKind::Mosaic,
                strength: 4.0,
            },
        });
        let [below, blurs, magnifiers] = split(&[blur.clone(), shape.clone()]);
        assert_eq!(below, vec![shape]);
        assert_eq!(blurs, vec![blur]);
        assert!(magnifiers.is_empty());
    }
}
