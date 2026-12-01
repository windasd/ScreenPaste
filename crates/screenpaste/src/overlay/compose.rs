//! The capture's result (C# `Rendering/Compositor.cs`): the region's pixels, with the captured
//! pointer when it is shown and every annotation drawn in, rendered off screen by the same
//! annotation renderer the overlay uses.

use screenpaste_core::editor::annotation::Annotation;
use screenpaste_core::geom::{Matrix, PixelRect, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::rendering::compositor::{self, CursorLayer};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand};
use windows::core::Result;

use super::Overlay;
use crate::app;
use crate::gfx::annotations::{AnnotationCache, Scene};
use crate::gfx::paint::Painter;
use crate::gfx::{bitmap_of, d2d, wic};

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
    let (w, h) = (base.width().max(1), base.height().max(1));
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
        let source_bitmap = bitmap_of(&target, shot)?;
        let base_bitmap = bitmap_of(&target, &base)?;

        target.BeginDraw();
        painter.set_transform(&Matrix::translation(-area.x as f64, -area.y as f64));
        let at = Rect::new(area.x as f64, area.y as f64, w as f64, h as f64);
        painter.bitmap(&base_bitmap, at, None, 1.0, false);
        let scene = Scene {
            source: shot,
            source_bitmap: &source_bitmap,
        };
        AnnotationCache::default().draw_all(&painter, 0, &scene, annotations);
        target.EndDraw(None, None)?;

        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        let mut img =
            BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)?;
        img.make_opaque();
        Ok(img)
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
                app::log_error(&format!("composing the capture failed: {}", e.message()));
                self.shot.crop(PixelRect::rounded(&self.selection))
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
}
