//! The capture's result (C# `CaptureOverlayWindow.Output.cs` + `Compositor`): the region's
//! pixels with every annotation drawn in, rendered off screen by the same annotation
//! renderer the overlay uses, then copied, saved or pinned.

use screenpaste_core::editor::annotation::Annotation;
use screenpaste_core::geom::{Matrix, PixelRect, Rect};
use screenpaste_core::image::BgraImage;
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

use crate::gfx::annotations::{AnnotationCache, Scene};
use crate::gfx::paint::Painter;
use crate::gfx::{bitmap_of, d2d, wic};

/// `region` of `shot` with `annotations` drawn over it, as one opaque image.
pub(super) fn compose(
    shot: &BgraImage,
    region: Rect,
    annotations: &[Annotation],
) -> Result<BgraImage> {
    let area = PixelRect::rounded(&region);
    let (w, h) = (area.width.max(1) as u32, area.height.max(1) as u32);
    if annotations.is_empty() {
        // Nothing drawn: the pixels as captured.
        if let Some(img) = shot.crop(area) {
            return Ok(img);
        }
    }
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

        target.BeginDraw();
        painter.set_transform(&Matrix::translation(-area.x as f64, -area.y as f64));
        let full = Rect::new(0.0, 0.0, shot.width() as f64, shot.height() as f64);
        painter.bitmap(&source_bitmap, full, None, 1.0, false);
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
