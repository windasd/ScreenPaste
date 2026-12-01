//! Port of the pure pixel parts of `src/ScreenPaste/Rendering/Compositor.cs`: the bare
//! screenshot crop with the captured pointer ([`crop_region`]) and a replayed snip's
//! flattened area pasted back over its screenshot ([`paste_region`]). Flattening the
//! annotation layers (shapes, stickers, ink, text, blur, magnifier) is drawing, done by the
//! Windows app's renderer.

use std::sync::Arc;

use crate::geom::{PixelRect, Point, Rect};
use crate::image::BgraImage;
use crate::rendering::cursor_alpha::placement;

/// The captured mouse pointer, drawn as part of the screenshot: its image (one unit a pixel)
/// and its top-left in the screenshot's px.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorLayer {
    pub image: Arc<BgraImage>,
    pub position: Point,
}

/// The bare screenshot crop for the selection (with the pointer, when it is shown and over
/// the area), in region-local coords. The pointer goes under every annotation, clipped to
/// the area; a pointer position between pixels is rounded to the nearest one.
pub fn crop_region(
    screenshot: &BgraImage,
    region_px: PixelRect,
    cursor: Option<&CursorLayer>,
) -> BgraImage {
    let crop = crop_clamped(screenshot, region_px);
    let Some((layer, at)) = cursor.and_then(|c| cursor_in(c, region_px).map(|at| (c, at))) else {
        return crop;
    };

    let (w, h) = (
        region_px.width.max(1) as u32,
        region_px.height.max(1) as u32,
    );
    let mut base = BgraImage::new(w, h);
    copy_into(&mut base, &crop, 0, 0);
    draw_over(
        &mut base,
        &layer.image,
        at.x.round() as i32,
        at.y.round() as i32,
    );
    base
}

/// `screenshot` with `region` written over it at `at`, pixel for pixel (clipped to the
/// screenshot): a replayed snip's flattened area back on the screen it was cut from.
pub fn paste_region(screenshot: &BgraImage, region: &BgraImage, at: PixelRect) -> BgraImage {
    let mut target = screenshot.clone();
    let (tw, th) = (i64::from(target.width()), i64::from(target.height()));
    let (ax, ay) = (i64::from(at.x), i64::from(at.y));
    let x = ax.clamp(0, tw);
    let y = ay.clamp(0, th);
    let w = (ax + i64::from(at.width).min(i64::from(region.width()))).min(tw) - x;
    let h = (ay + i64::from(at.height).min(i64::from(region.height()))).min(th) - y;
    if w > 0 && h > 0 {
        copy_rect(
            &mut target,
            region,
            ((x - ax) as usize, (y - ay) as usize),
            (x as usize, y as usize),
            (w as usize, h as usize),
        );
    }
    target
}

fn cursor_in(cursor: &CursorLayer, region_px: PixelRect) -> Option<Rect> {
    placement::in_region(
        cursor.position,
        i32::try_from(cursor.image.width()).unwrap_or(i32::MAX),
        i32::try_from(cursor.image.height()).unwrap_or(i32::MAX),
        region_px,
    )
}

/// The screenshot's part under `r`, moved onto the screenshot and at least a pixel wide and
/// tall where it reaches off it (C# `ClampRect`).
fn crop_clamped(screenshot: &BgraImage, r: PixelRect) -> BgraImage {
    let (sw, sh) = (
        i32::try_from(screenshot.width()).unwrap_or(i32::MAX),
        i32::try_from(screenshot.height()).unwrap_or(i32::MAX),
    );
    let x = r.x.min(sw - 1).max(0);
    let y = r.y.min(sh - 1).max(0);
    let w = r.width.min(sw - x).max(1);
    let h = r.height.min(sh - y).max(1);
    screenshot
        .crop(PixelRect::new(x, y, w, h))
        .unwrap_or_else(|| BgraImage::new(w as u32, h as u32))
}

/// `src` copied into `dst` with its top-left at (`x`, `y`), clipped.
fn copy_into(dst: &mut BgraImage, src: &BgraImage, x: usize, y: usize) {
    let w = (src.width() as usize).min((dst.width() as usize).saturating_sub(x));
    let h = (src.height() as usize).min((dst.height() as usize).saturating_sub(y));
    copy_rect(dst, src, (0, 0), (x, y), (w, h));
}

/// A `size` block of `src` from `from` written over `dst` at `to`; both must hold it.
fn copy_rect(
    dst: &mut BgraImage,
    src: &BgraImage,
    from: (usize, usize),
    to: (usize, usize),
    size: (usize, usize),
) {
    let (src_stride, dst_stride) = (src.stride(), dst.stride());
    let row_bytes = size.0 * 4;
    let src_pixels = src.pixels();
    let dst_pixels = dst.pixels_mut();
    for row in 0..size.1 {
        let s = (from.1 + row) * src_stride + from.0 * 4;
        let d = (to.1 + row) * dst_stride + to.0 * 4;
        dst_pixels[d..d + row_bytes].copy_from_slice(&src_pixels[s..s + row_bytes]);
    }
}

/// `src` drawn over `dst` with its top-left at (`x`, `y`), source-over on premultiplied
/// pixels, clipped to `dst`.
fn draw_over(dst: &mut BgraImage, src: &BgraImage, x: i32, y: i32) {
    let (dw, dh) = (i64::from(dst.width()), i64::from(dst.height()));
    let (sw, sh) = (i64::from(src.width()), i64::from(src.height()));
    let (x, y) = (i64::from(x), i64::from(y));
    let (dst_stride, src_stride) = (dst.stride(), src.stride());
    let src_pixels = src.pixels();
    let dst_pixels = dst.pixels_mut();
    for sy in 0..sh {
        let ty = y + sy;
        if !(0..dh).contains(&ty) {
            continue;
        }
        for sx in 0..sw {
            let tx = x + sx;
            if !(0..dw).contains(&tx) {
                continue;
            }
            let s = sy as usize * src_stride + sx as usize * 4;
            let d = ty as usize * dst_stride + tx as usize * 4;
            let keep = 255 - u32::from(src_pixels[s + 3]);
            for c in 0..4 {
                let under = (u32::from(dst_pixels[d + c]) * keep + 127) / 255;
                dst_pixels[d + c] = (u32::from(src_pixels[s + c]) + under).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! The compositor's snip-context layers: the captured pointer drawn into the base of the
    //! snip (under every annotation, clipped to the area), and a replayed snip's flattened
    //! area pasted back over its screenshot.

    use super::*;
    use crate::color::Color;

    const BLUE: Color = Color::from_rgb(0, 0, 255);
    const RED: Color = Color::from_rgb(255, 0, 0);

    fn solid(w: u32, h: u32, c: Color) -> BgraImage {
        BgraImage::filled(w, h, c)
    }

    fn pixel_at(bmp: &BgraImage, x: i32, y: i32) -> Color {
        bmp.pixel(x, y).unwrap()
    }

    #[test]
    fn crop_region_with_a_cursor_hanging_over_the_top_left_draws_only_the_overlap() {
        // Arrange: an 8x8 screen, the area (2,2)-(6,6), a 3x3 pointer at (1,1).
        let cursor = CursorLayer {
            image: Arc::new(solid(3, 3, RED)),
            position: Point::new(1.0, 1.0),
        };

        // Act
        let crop = crop_region(
            &solid(8, 8, BLUE),
            PixelRect::new(2, 2, 4, 4),
            Some(&cursor),
        );

        // Assert: the pointer covers area pixels (0,0)-(1,1), the rest is screen.
        assert_eq!(4, crop.width());
        assert_eq!(RED, pixel_at(&crop, 0, 0));
        assert_eq!(RED, pixel_at(&crop, 1, 1));
        assert_eq!(BLUE, pixel_at(&crop, 2, 2));
        assert_eq!(BLUE, pixel_at(&crop, 3, 0));
    }

    #[test]
    fn crop_region_with_the_cursor_elsewhere_is_the_bare_screenshot() {
        let cursor = CursorLayer {
            image: Arc::new(solid(2, 2, RED)),
            position: Point::new(6.0, 6.0),
        };

        let crop = crop_region(
            &solid(8, 8, BLUE),
            PixelRect::new(0, 0, 4, 4),
            Some(&cursor),
        );

        assert_eq!(BLUE, pixel_at(&crop, 3, 3));
    }

    #[test]
    fn crop_region_draws_a_translucent_cursor_over_the_screen() {
        let cursor = CursorLayer {
            image: Arc::new(solid(1, 1, Color::from_argb(0, 0, 0, 0))),
            position: Point::new(0.0, 0.0),
        };

        let crop = crop_region(
            &solid(2, 2, BLUE),
            PixelRect::new(0, 0, 2, 2),
            Some(&cursor),
        );

        assert_eq!(BLUE, pixel_at(&crop, 0, 0));
    }

    #[test]
    fn paste_region_puts_the_flattened_area_back_over_its_screenshot() {
        // Act
        let backdrop = paste_region(
            &solid(6, 5, BLUE),
            &solid(2, 3, RED),
            PixelRect::new(1, 2, 2, 3),
        );

        // Assert
        assert_eq!(6, backdrop.width());
        assert_eq!(5, backdrop.height());
        assert_eq!(RED, pixel_at(&backdrop, 1, 2));
        assert_eq!(RED, pixel_at(&backdrop, 2, 4));
        assert_eq!(BLUE, pixel_at(&backdrop, 0, 2));
        assert_eq!(BLUE, pixel_at(&backdrop, 3, 3));
        assert_eq!(BLUE, pixel_at(&backdrop, 1, 1));
    }

    #[test]
    fn paste_region_clips_an_area_that_reaches_past_the_screenshot() {
        let backdrop = paste_region(
            &solid(4, 4, BLUE),
            &solid(3, 3, RED),
            PixelRect::new(2, 2, 3, 3),
        );

        assert_eq!(RED, pixel_at(&backdrop, 3, 3));
        assert_eq!(BLUE, pixel_at(&backdrop, 1, 1));
    }

    #[test]
    fn paste_region_clips_an_area_that_starts_before_the_screenshot() {
        let backdrop = paste_region(
            &solid(4, 4, BLUE),
            &solid(3, 3, RED),
            PixelRect::new(-1, -1, 3, 3),
        );

        assert_eq!(RED, pixel_at(&backdrop, 0, 0));
        assert_eq!(RED, pixel_at(&backdrop, 1, 1));
        assert_eq!(BLUE, pixel_at(&backdrop, 2, 2));
    }
}
