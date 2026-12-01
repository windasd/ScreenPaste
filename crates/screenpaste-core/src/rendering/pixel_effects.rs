//! Port of `src/ScreenPaste/Rendering/PixelEffects.cs`, plus the pixel work of
//! `PinRenderer.Orient` (WPF's `TransformedBitmap` for a pin's quarter turns and flips).
//!
//! A pin's colour effects (Snipaste's 5 and 6): grayscale and invert on BGRA bytes. The
//! pixels are premultiplied (each colour channel at most its alpha), which both effects keep
//! valid without unpremultiplying: grayscale is a weighted sum, and invert is c' = a - c.
//! Alpha never changes. The byte versions are pure and return new buffers, so they are unit
//! tested directly.

use std::fmt;
use std::sync::Arc;

use crate::geom::{Matrix, Point, Rect};
use crate::image::BgraImage;

// Rec. 601 luma in 1/256ths (R 0.299, G 0.587, B 0.114); they sum to 256, so white stays white.
const RED_WEIGHT: u32 = 77;
const GREEN_WEIGHT: u32 = 150;
const BLUE_WEIGHT: u32 = 29;

/// BGRA data whose length is not a whole number of 4-byte pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartialPixelError {
    pub len: usize,
}

impl fmt::Display for PartialPixelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "BGRA data must be whole 4-byte pixels ({} bytes given)",
            self.len
        )
    }
}

impl std::error::Error for PartialPixelError {}

/// Each pixel's luma in all three colour channels.
pub fn grayscale(bgra: &[u8]) -> Result<Vec<u8>, PartialPixelError> {
    map_pixels(bgra, gray_pixel)
}

/// Each colour channel turned into its negative within the pixel's alpha.
pub fn invert(pbgra: &[u8]) -> Result<Vec<u8>, PartialPixelError> {
    map_pixels(pbgra, invert_pixel)
}

/// `source` with the chosen effects (grayscale first, then invert), as a new image of the
/// same size; the source itself (the same `Arc`) when neither is on.
pub fn apply(source: &Arc<BgraImage>, grayscale: bool, invert: bool) -> Arc<BgraImage> {
    if !grayscale && !invert {
        return Arc::clone(source);
    }
    let mut result = BgraImage::clone(source);
    for px in result.pixels_mut().chunks_exact_mut(4) {
        if grayscale {
            gray_pixel(px);
        }
        if invert {
            invert_pixel(px);
        }
    }
    Arc::new(result)
}

/// `image` turned and flipped by `orientation`, an orientation matrix (entries 0 and ±1, as
/// `PinTransformState::orientation` builds it), moved back to the origin: what WPF's
/// `TransformedBitmap` gives for such a matrix, pixel for pixel. Every source pixel lands on
/// exactly one target pixel, found from where its centre goes.
pub fn orient(image: &BgraImage, orientation: &Matrix) -> BgraImage {
    let (w, h) = (image.width(), image.height());
    let bounds = Rect::new(0.0, 0.0, f64::from(w), f64::from(h)).transform(orientation);
    let out_w = bounds.width.round() as u32;
    let out_h = bounds.height.round() as u32;
    let mut out = BgraImage::new(out_w, out_h);
    let (src_stride, out_stride) = (image.stride(), out.stride());
    let src = image.pixels();
    let dst = out.pixels_mut();
    for y in 0..h {
        for x in 0..w {
            let p = orientation.transform(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
            let (dx, dy) = ((p.x - bounds.x).floor(), (p.y - bounds.y).floor());
            if dx < 0.0 || dy < 0.0 || dx >= f64::from(out_w) || dy >= f64::from(out_h) {
                continue;
            }
            let from = y as usize * src_stride + x as usize * 4;
            let to = dy as usize * out_stride + dx as usize * 4;
            dst[to..to + 4].copy_from_slice(&src[from..from + 4]);
        }
    }
    out
}

fn map_pixels(pixels: &[u8], effect: fn(&mut [u8])) -> Result<Vec<u8>, PartialPixelError> {
    if pixels.len() % 4 != 0 {
        return Err(PartialPixelError { len: pixels.len() });
    }
    let mut result = pixels.to_vec();
    result.chunks_exact_mut(4).for_each(effect);
    Ok(result)
}

fn gray_pixel(px: &mut [u8]) {
    let weighted = u32::from(px[2]) * RED_WEIGHT
        + u32::from(px[1]) * GREEN_WEIGHT
        + u32::from(px[0]) * BLUE_WEIGHT;
    let luma = ((weighted + 128) >> 8) as u8;
    px[..3].fill(luma);
}

fn invert_pixel(px: &mut [u8]) {
    let a = px[3];
    for c in &mut px[..3] {
        *c = negative(*c, a);
    }
}

/// A channel above its alpha (not valid premultiplied data) clamps to black.
fn negative(channel: u8, alpha: u8) -> u8 {
    alpha.saturating_sub(channel)
}

#[cfg(test)]
mod tests {
    //! A pin's grayscale (5) and invert (6) on BGRA bytes. Pins hold premultiplied pixels
    //! (every colour channel is at most its alpha), so invert is c' = a - c and the alpha
    //! never changes.

    use super::*;
    use crate::color::Color;

    // ---------------------------------------------------------------- grayscale ---

    #[test]
    fn grayscale_opaque_red_becomes_its_luminance() {
        let gray = grayscale(&[0, 0, 255, 255]).unwrap();

        assert_eq!(vec![77, 77, 77, 255], gray);
    }

    #[test]
    fn grayscale_keeps_white_and_black() {
        let gray = grayscale(&[255, 255, 255, 255, 0, 0, 0, 255]).unwrap();

        assert_eq!(vec![255, 255, 255, 255, 0, 0, 0, 255], gray);
    }

    #[test]
    fn grayscale_preserves_alpha_and_stays_premultiplied() {
        // Arrange: half-transparent white, premultiplied.
        let pixels = [128, 128, 128, 128, 0, 0, 0, 0];

        // Act
        let gray = grayscale(&pixels).unwrap();

        // Assert: colour never exceeds alpha; a transparent pixel stays transparent black.
        assert_eq!(vec![128, 128, 128, 128, 0, 0, 0, 0], gray);
    }

    #[test]
    fn grayscale_leaves_its_input_alone() {
        let pixels = [10, 20, 30, 255];

        let _ = grayscale(&pixels);

        assert_eq!([10, 20, 30, 255], pixels);
    }

    // ---------------------------------------------------------------- invert ---

    #[test]
    fn invert_opaque_is_the_usual_negative() {
        assert_eq!(
            vec![245, 235, 225, 255],
            invert(&[10, 20, 30, 255]).unwrap()
        );
    }

    #[test]
    fn invert_premultiplied_subtracts_from_alpha() {
        assert_eq!(vec![118, 108, 98, 128], invert(&[10, 20, 30, 128]).unwrap());
    }

    #[test]
    fn invert_transparent_pixel_stays_transparent_black() {
        assert_eq!(vec![0, 0, 0, 0], invert(&[0, 0, 0, 0]).unwrap());
    }

    #[test]
    fn invert_twice_returns_the_original() {
        let pixels = [10, 20, 30, 255, 1, 64, 100, 128, 0, 0, 0, 0, 7, 7, 7, 7];

        let twice = invert(&invert(&pixels).unwrap()).unwrap();

        assert_eq!(pixels.to_vec(), twice);
    }

    #[test]
    fn invert_leaves_its_input_alone() {
        let pixels = [10, 20, 30, 255];

        let _ = invert(&pixels);

        assert_eq!([10, 20, 30, 255], pixels);
    }

    #[test]
    fn effects_reject_a_partial_pixel() {
        assert_eq!(Err(PartialPixelError { len: 3 }), invert(&[1, 2, 3]));
        assert_eq!(
            Err(PartialPixelError { len: 5 }),
            grayscale(&[1, 2, 3, 4, 5])
        );
    }

    // ---------------------------------------------------------------- bitmaps ---

    fn image(pixels: &[u8]) -> Arc<BgraImage> {
        Arc::new(BgraImage::from_pixels(1, 1, pixels.to_vec()).unwrap())
    }

    #[test]
    fn apply_to_a_straight_alpha_colour_works_on_its_premultiplied_pixels() {
        // Arrange: half-transparent red, straight alpha; a BgraImage holds it premultiplied
        // as (0, 0, 128, 128).
        let src = Arc::new(BgraImage::filled(1, 1, Color::from_argb(128, 255, 0, 0)));

        // Act
        let inverted = apply(&src, false, true);

        // Assert: premultiplied (0,0,128,128) inverted is half-transparent cyan.
        assert_eq!(&[128, 128, 0, 128], inverted.pixels());
    }

    #[test]
    fn apply_both_effects_grays_then_inverts() {
        let src = image(&[0, 0, 255, 255]);

        let result = apply(&src, true, true);

        assert_eq!(&[178, 178, 178, 255], result.pixels());
        assert_eq!((1, 1), (result.width(), result.height()));
    }

    #[test]
    fn apply_no_effect_returns_the_source_itself() {
        let src = image(&[1, 2, 3, 255]);

        assert!(Arc::ptr_eq(&src, &apply(&src, false, false)));
    }

    // ---------------------------------------------------------------- orientation ---

    #[test]
    fn orient_with_the_identity_copies_the_image() {
        let src = BgraImage::from_pixels(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();

        assert_eq!(src, orient(&src, &Matrix::IDENTITY));
    }

    #[test]
    fn orient_a_quarter_turn_swaps_the_sides() {
        let src = BgraImage::from_pixels(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();

        let turned = orient(&src, &Matrix::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0));

        assert_eq!((1, 2), (turned.width(), turned.height()));
        assert_eq!(&[1, 2, 3, 255, 4, 5, 6, 255], turned.pixels());
    }
}
