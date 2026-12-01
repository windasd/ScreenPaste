//! Drawing a pin (C# `PinWindow.cs`'s frame, image and flash, and the thumbnail marquee)
//! into a per-pixel-alpha layered window: Direct2D draws into a DC render target bound to a
//! 32-bit DIB, and `UpdateLayeredWindow` puts the DIB on screen with the pin's opacity, its
//! position and its size in one go. Transparent pixels let clicks through, so a PNG's
//! transparent parts behave as they did in WPF; WS_EX_TRANSPARENT makes the whole pin
//! click-through.

use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{Matrix, PixelRect, Rect};
use screenpaste_core::image::BgraImage;
use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, WICBitmapInterpolationModeFant,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Interface, Result};

use super::{Pin, manager};
use crate::gfx::paint::Painter;
use crate::gfx::{base_target, bitmap_of, d2d, rect_f, wic};

/// The frame's colours (C# `FrameBrush`, `ClickThroughFrameBrush`, `SelectedFrameBrush`).
const FRAME: Color = Color::from_argb(0xAA, 0x3D, 0xA9, 0xFC);
const CLICK_THROUGH_FRAME: Color = Color::from_argb(0x40, 0x3D, 0xA9, 0xFC);
const SELECTED_FRAME: Color = Color::from_rgb(0xFF, 0x9F, 0x1C);
/// A right-drag's marquee (C# `MarqueeStroke`, `MarqueeFill`).
const MARQUEE_STROKE: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);
const MARQUEE_FILL: Color = Color::from_argb(0x33, 0x3D, 0xA9, 0xFC);
/// The shadow's darkest alpha next to the frame: deeper while the pin has the focus, faint
/// while clicks go through it.
const SHADOW_FOCUSED: u8 = 0x60;
const SHADOW_IDLE: u8 = 0x30;
const SHADOW_CLICK_THROUGH: u8 = 0x14;
/// Transparent black: what a layered window shows nothing with.
const CLEAR: Color = Color::from_argb(0, 0, 0, 0);

/// The alpha of shadow ring `ring` (0 next to the frame) of a `margin` px shadow whose
/// darkest ring is `peak`: a quadratic fall-off to nothing at the window's edge.
pub(super) fn shadow_alpha(ring: i32, margin: i32, peak: u8) -> u8 {
    if margin <= 0 || ring < 0 || ring >= margin {
        return 0;
    }
    let t = 1.0 - (f64::from(ring) + 0.5) / f64::from(margin);
    (f64::from(peak) * t * t).round() as u8
}

/// A 32-bit top-down DIB selected into a memory DC: what the layered window shows.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Dib {
    fn new(width: i32, height: i32) -> Option<Dib> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a memory DC and a DIB section owned by the returned value, released in Drop;
        // on failure everything created here is released before returning.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap.into());
            Some(Dib {
                dc,
                bitmap,
                old,
                width,
                height,
            })
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: the DC and bitmap were created in `Dib::new` and are released once here.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// How a frame went.
enum Drawn {
    Ok,
    /// The device was lost; a new render target may do better.
    Lost,
    Failed,
}

/// A layered window's drawing surface: a DIB sized to the window and a Direct2D DC render
/// target bound to it, recreated after a device loss. Bitmaps belong to one render target,
/// so callers re-upload theirs when the generation changes.
#[derive(Default)]
pub(super) struct LayeredSurface {
    target: Option<(ID2D1DCRenderTarget, Painter)>,
    generation: u64,
    dib: Option<Dib>,
}

impl LayeredSurface {
    /// Draw one frame of `bounds`' size and show it there (physical screen px), faded to
    /// `opacity`. False when nothing could be drawn.
    pub(super) fn render(
        &mut self,
        hwnd: HWND,
        bounds: PixelRect,
        opacity: f64,
        draw: &mut dyn FnMut(&Painter, u64),
    ) -> bool {
        let (w, h) = (bounds.width.max(1), bounds.height.max(1));
        if !self
            .dib
            .as_ref()
            .is_some_and(|d| d.width == w && d.height == h)
        {
            self.dib = None; // the old one goes first: they can be large
            self.dib = Dib::new(w, h);
        }
        let Some(dc) = self.dib.as_ref().map(|d| d.dc) else {
            return false;
        };
        let mut drawn = self.draw_into(dc, w, h, draw);
        if matches!(drawn, Drawn::Lost) {
            drawn = self.draw_into(dc, w, h, draw);
        }
        if !matches!(drawn, Drawn::Ok) {
            return false;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let at = POINT {
            x: bounds.x,
            y: bounds.y,
        };
        let size = SIZE { cx: w, cy: h };
        let origin = POINT::default();
        // SAFETY: every pointer refers to a local that outlives the call; the DC holds a DIB
        // of exactly `size`.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    }

    fn draw_into(&mut self, dc: HDC, w: i32, h: i32, draw: &mut dyn FnMut(&Painter, u64)) -> Drawn {
        if !self.ensure_target() {
            return Drawn::Failed;
        }
        let generation = self.generation;
        let Some((target, painter)) = self.target.as_ref() else {
            return Drawn::Failed;
        };
        let rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        // SAFETY: binding our render target to our own memory DC, then one frame between
        // BeginDraw and EndDraw.
        let result = unsafe {
            if target.BindDC(dc, &rect).is_err() {
                return Drawn::Failed;
            }
            target.BeginDraw();
            painter.clear(CLEAR);
            draw(painter, generation);
            target.EndDraw(None, None)
        };
        match result {
            Ok(()) => Drawn::Ok,
            Err(e) if e.code() == D2DERR_RECREATE_TARGET => {
                self.target = None;
                Drawn::Lost
            }
            Err(_) => Drawn::Failed,
        }
    }

    fn ensure_target(&mut self) -> bool {
        if self.target.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                // 96 dpi: one Direct2D unit is one physical pixel.
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            // SAFETY: plain factory call with valid properties.
            let created = unsafe { d2d().and_then(|f| f.CreateDCRenderTarget(&props)) };
            let Ok(target) = created else {
                return false;
            };
            // SAFETY: configuring our own render target. Transparent pixels cannot carry
            // ClearType's colour fringes.
            unsafe { target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
            let Ok(painter) = Painter::new(&base_target(&target)) else {
                return false;
            };
            self.target = Some((target, painter));
            self.generation += 1;
        }
        true
    }
}

/// The pin's image uploaded to the current render target.
pub(super) struct BitmapCache {
    generation: u64,
    image: Arc<BgraImage>,
    bitmap: ID2D1Bitmap,
    size: (u32, u32),
}

/// `image` as a bitmap of `painter`'s target, uploaded again only when the image or the
/// target changed. An image larger than the target takes is shown from a smaller copy.
fn cached_bitmap(
    cache: &mut Option<BitmapCache>,
    painter: &Painter,
    generation: u64,
    image: &Arc<BgraImage>,
) -> Option<(ID2D1Bitmap, (u32, u32))> {
    if let Some(c) = cache
        .as_ref()
        .filter(|c| c.generation == generation && Arc::ptr_eq(&c.image, image))
    {
        return Some((c.bitmap.clone(), c.size));
    }
    // SAFETY: querying a live render target.
    let max = unsafe { painter.target().GetMaximumBitmapSize() }.max(1);
    let fitted = if image.width() > max || image.height() > max {
        downscaled(image, max).ok()?
    } else {
        BgraImage::clone(image)
    };
    let bitmap = bitmap_of(painter.target(), &fitted).ok()?;
    let size = (fitted.width(), fitted.height());
    *cache = Some(BitmapCache {
        generation,
        image: Arc::clone(image),
        bitmap: bitmap.clone(),
        size,
    });
    Some((bitmap, size))
}

/// `image` shrunk (Fant) so neither side exceeds `max`.
fn downscaled(image: &BgraImage, max: u32) -> Result<BgraImage> {
    let k = f64::from(max) / f64::from(image.width().max(image.height()));
    let w = ((f64::from(image.width()) * k).floor() as u32).clamp(1, max);
    let h = ((f64::from(image.height()) * k).floor() as u32).clamp(1, max);
    let factory = wic()?;
    // SAFETY: WIC reads `image`'s pixels during this call only; the scaler writes into a
    // buffer sized for its output.
    unsafe {
        let source = factory.CreateBitmapFromMemory(
            image.width(),
            image.height(),
            &GUID_WICPixelFormat32bppPBGRA,
            image.stride() as u32,
            image.pixels(),
        )?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&source, w, h, WICBitmapInterpolationModeFant)?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        scaler.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)
    }
}

/// Everything a pin's frame needs, in window px.
pub(super) struct PinScene {
    /// The shadow's width; the frame starts there.
    margin: i32,
    window: (i32, i32),
    /// Where the image (or the thumbnail's part) shows.
    viewport: Rect,
    /// Source image px to window px.
    transform: Matrix,
    source: (u32, u32),
    /// Shown at exactly one screen px per image px: drawn pixel for pixel.
    exact: bool,
    frame: Color,
    shadow_peak: u8,
    /// Quick save's white flash over the image.
    flash: f64,
    marquee: Option<Rect>,
}

/// Draw the pin: the shadow, the image clipped to its viewport with the flash and the
/// marquee over it, and the frame.
fn draw_pin(p: &Painter, scene: &PinScene, bitmap: Option<&(ID2D1Bitmap, (u32, u32))>) {
    let m = f64::from(scene.margin);
    let (ww, wh) = (f64::from(scene.window.0), f64::from(scene.window.1));
    let frame_rect = Rect::new(m, m, (ww - 2.0 * m).max(0.0), (wh - 2.0 * m).max(0.0));
    for ring in 0..scene.margin {
        let alpha = shadow_alpha(ring, scene.margin, scene.shadow_peak);
        if alpha > 0 {
            let d = f64::from(ring) + 0.5;
            p.stroke_rounded(
                frame_rect.inflate(d, d),
                d,
                Color::BLACK.with_alpha(alpha),
                1.0,
            );
        }
    }

    p.push_clip(scene.viewport);
    if let Some((bmp, (bw, bh))) = bitmap {
        let to_window = Matrix::scaling(
            f64::from(scene.source.0) / f64::from((*bw).max(1)),
            f64::from(scene.source.1) / f64::from((*bh).max(1)),
        )
        .then(&scene.transform);
        p.set_transform(&to_window);
        let exact = scene.exact && (*bw, *bh) == scene.source;
        draw_image(
            p,
            bmp,
            Rect::new(0.0, 0.0, f64::from(*bw), f64::from(*bh)),
            exact,
        );
        p.set_transform(&Matrix::IDENTITY);
    }
    if scene.flash > 0.0 {
        p.fill_rect(scene.viewport, Color::WHITE.with_opacity(scene.flash));
    }
    if let Some(marquee) = scene.marquee {
        p.fill_rect(marquee, MARQUEE_FILL);
        p.stroke_rect(marquee.inflate(-0.5, -0.5), MARQUEE_STROKE, 1.0);
    }
    p.pop_clip();

    p.stroke_rect(frame_rect.inflate(-0.5, -0.5), scene.frame, 1.0);
}

/// The image smoothed with high-quality cubic sampling (WPF's HighQuality scaling) where
/// Direct2D 1.1 offers it, or pixel for pixel at 100%.
fn draw_image(p: &Painter, bmp: &ID2D1Bitmap, dest: Rect, exact: bool) {
    if !exact {
        if let Ok(dc) = p.target().cast::<ID2D1DeviceContext>() {
            // SAFETY: drawing between BeginDraw and EndDraw on the painter's own target.
            unsafe {
                dc.DrawBitmap(
                    bmp,
                    Some(&rect_f(dest)),
                    1.0,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
            return;
        }
    }
    p.bitmap(bmp, dest, None, 1.0, !exact);
}

impl Pin {
    /// Draw the pin into a window of `bounds` (physical screen px) and show it there.
    pub(super) fn render_window(&mut self, bounds: PixelRect) {
        let image = self.effected();
        let scene = self.scene(bounds);
        let mut surface = std::mem::take(&mut self.surface);
        let mut cache = self.bitmap.take();
        {
            let mut draw = |p: &Painter, generation: u64| {
                let bitmap = cached_bitmap(&mut cache, p, generation, &image);
                draw_pin(p, &scene, bitmap.as_ref());
            };
            surface.render(self.hwnd, bounds, self.state.opacity(), &mut draw);
        }
        self.surface = surface;
        self.bitmap = cache;
    }

    fn scene(&self, bounds: PixelRect) -> PinScene {
        let inset = f64::from(self.inset());
        let (w, h) = self.shown_size();
        let viewport = Rect::new(inset, inset, f64::from(w), f64::from(h));
        let scale = self.display_scale();
        let crop = self
            .thumb
            .view
            .map_or(screenpaste_core::geom::Point::ORIGIN, |v| v.crop.top_left());
        let (sw, sh) = self.source_size();
        let transform = super::layout::image_transform(
            &self.state.orientation(),
            f64::from(sw),
            f64::from(sh),
            scale,
            viewport.top_left(),
            crop,
        );
        let selected = manager::is_selected(&self.key);
        PinScene {
            margin: self.margin(),
            window: (bounds.width, bounds.height),
            viewport,
            transform,
            source: (sw.max(1) as u32, sh.max(1) as u32),
            exact: scale == (1.0, 1.0),
            frame: if self.click_through {
                CLICK_THROUGH_FRAME
            } else if selected {
                SELECTED_FRAME
            } else {
                FRAME
            },
            shadow_peak: if self.click_through {
                SHADOW_CLICK_THROUGH
            } else if self.active {
                SHADOW_FOCUSED
            } else {
                SHADOW_IDLE
            },
            flash: self.flash_opacity(),
            marquee: self.thumb.marquee.map(|m| m.offset(inset, inset)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dc_render_target_offers_the_device_context() {
        let mut surface = LayeredSurface::default();
        assert!(surface.ensure_target());
        let (target, _) = surface.target.as_ref().expect("target");

        assert!(target.cast::<ID2D1DeviceContext>().is_ok());
    }

    #[test]
    fn the_shadow_fades_out_towards_the_window_edge() {
        let alphas: Vec<u8> = (0..8).map(|ring| shadow_alpha(ring, 8, 0x60)).collect();

        assert!(alphas.windows(2).all(|pair| pair[0] >= pair[1]));
        assert!(alphas[0] > 0x40);
        assert!(alphas[7] <= 2);
    }

    #[test]
    fn there_is_no_shadow_outside_its_margin() {
        assert_eq!(shadow_alpha(-1, 8, 0x60), 0);
        assert_eq!(shadow_alpha(8, 8, 0x60), 0);
        assert_eq!(shadow_alpha(0, 0, 0x60), 0);
    }
}
