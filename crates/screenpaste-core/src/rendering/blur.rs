//! The blur tool's pixels (C# `BlurEffects` + `LayerSampler`): a Gaussian blur or a mosaic
//! of what lies under a region, on premultiplied BGRA.
//!
//! The C# app let WPF's `BlurEffect` blur a sampled bitmap and drew a mosaic as a shrunk copy
//! stretched back without smoothing. Here both are computed on the CPU once per region
//! change: a Gaussian as three box blurs (within a few percent of a true Gaussian), a mosaic
//! as the average of each block.

use crate::editor::annotation::BlurSpec;
use crate::editor::tool_kind::BlurKind;
use crate::geom::PixelRect;
use crate::image::BgraImage;

/// The pixels of `area` in `source`, reaching past its edges by repeating the edge pixels
/// (so a region dragged over the border stays opaque, as `LayerSampler.Crop` stretched).
pub fn sample_clamped(source: &BgraImage, area: PixelRect) -> BgraImage {
    let (w, h) = (area.width.max(1) as u32, area.height.max(1) as u32);
    let mut out = BgraImage::new(w, h);
    if source.is_empty() {
        return out;
    }
    let max_x = source.width() as i32 - 1;
    let max_y = source.height() as i32 - 1;
    let stride = out.stride();
    let src = source.pixels();
    let dst = out.pixels_mut();
    for y in 0..h as i32 {
        let sy = (area.y + y).clamp(0, max_y) as usize;
        for x in 0..w as i32 {
            let sx = (area.x + x).clamp(0, max_x) as usize;
            let s = sy * source.stride() + sx * 4;
            let d = y as usize * stride + x as usize * 4;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    out
}

/// Box sizes for three passes approximating a Gaussian of `sigma`
/// (Kovesi, "Fast almost-Gaussian filtering").
fn box_sizes(sigma: f64) -> [usize; 3] {
    const PASSES: f64 = 3.0;
    let ideal = (12.0 * sigma * sigma / PASSES + 1.0).sqrt();
    let mut lower = ideal.floor() as i64;
    if lower % 2 == 0 {
        lower -= 1;
    }
    let lower = lower.max(1);
    let upper = lower + 2;
    let l = lower as f64;
    let m = ((12.0 * sigma * sigma - PASSES * l * l - 4.0 * PASSES * l - 3.0 * PASSES)
        / (-4.0 * l - 4.0))
        .round();
    let mut sizes = [0usize; 3];
    for (i, s) in sizes.iter_mut().enumerate() {
        *s = if (i as f64) < m {
            lower as usize
        } else {
            upper as usize
        };
    }
    sizes
}

/// One horizontal box pass of half-width `r`, edges clamped.
fn box_horizontal(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let window = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w * 4;
        for c in 0..4 {
            let at =
                |x: isize| -> u32 { src[row + x.clamp(0, w as isize - 1) as usize * 4 + c] as u32 };
            let mut sum: u32 = (-(r as isize)..=r as isize).map(at).sum();
            for x in 0..w {
                dst[row + x * 4 + c] = ((sum + window / 2) / window) as u8;
                sum += at(x as isize + r as isize + 1);
                sum -= at(x as isize - r as isize);
            }
        }
    }
}

/// The image turned a quarter (rows become columns), so the vertical pass reuses the
/// horizontal one.
fn transpose(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let d = (x * h + y) * 4;
            out[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    out
}

/// A Gaussian blur of the whole image with WPF's `BlurEffect.Radius` (sigma = radius / 3),
/// edges clamped. A radius under 1 returns the image unchanged.
pub fn gaussian(image: &BgraImage, radius: f64) -> BgraImage {
    if radius < 1.0 || image.is_empty() {
        return image.clone();
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let sigma = radius / 3.0;
    let mut a = image.pixels().to_vec();
    let mut b = vec![0u8; a.len()];
    for size in box_sizes(sigma) {
        box_horizontal(&a, &mut b, w, h, (size - 1) / 2);
        std::mem::swap(&mut a, &mut b);
    }
    let mut t = transpose(&a, w, h);
    let mut u = vec![0u8; t.len()];
    for size in box_sizes(sigma) {
        box_horizontal(&t, &mut u, h, w, (size - 1) / 2);
        std::mem::swap(&mut t, &mut u);
    }
    let pixels = transpose(&t, h, w);
    BgraImage::from_pixels(w as u32, h as u32, pixels).unwrap_or_else(|| image.clone())
}

/// A mosaic: every `block`×`block` square (aligned at the top-left) painted its average
/// colour. The block is held to 2..=the shorter side, as in C#.
pub fn mosaic(image: &BgraImage, block: f64) -> BgraImage {
    if image.is_empty() {
        return image.clone();
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let shorter = w.min(h).max(2) as f64;
    let block = block.clamp(2.0, shorter).round() as usize;
    let src = image.pixels();
    let mut out = image.clone();
    let dst = out.pixels_mut();
    for by in (0..h).step_by(block) {
        for bx in (0..w).step_by(block) {
            let (ex, ey) = ((bx + block).min(w), (by + block).min(h));
            let mut sum = [0u64; 4];
            for y in by..ey {
                for x in bx..ex {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += src[i + c] as u64;
                    }
                }
            }
            let n = ((ex - bx) * (ey - by)) as u64;
            let avg = sum.map(|s| ((s + n / 2) / n) as u8);
            for y in by..ey {
                for x in bx..ex {
                    let i = (y * w + x) * 4;
                    dst[i..i + 4].copy_from_slice(&avg);
                }
            }
        }
    }
    out
}

/// The blurred pixels a region at `area` shows over `source`: a Gaussian samples a margin
/// (it bleeds outward) and trims it after, so the edge does not fade.
pub fn region(source: &BgraImage, area: PixelRect, spec: BlurSpec) -> BgraImage {
    match spec.kind {
        BlurKind::Mosaic => mosaic(&sample_clamped(source, area), spec.strength),
        BlurKind::Gaussian => {
            let pad = spec.strength.max(0.1).ceil() as i32 + 1;
            let padded = PixelRect::new(
                area.x - pad,
                area.y - pad,
                area.width + 2 * pad,
                area.height + 2 * pad,
            );
            let blurred = gaussian(&sample_clamped(source, padded), spec.strength);
            blurred
                .crop(PixelRect::new(
                    pad,
                    pad,
                    area.width.max(1),
                    area.height.max(1),
                ))
                .unwrap_or_else(|| sample_clamped(source, area))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    fn striped(w: u32, h: u32) -> BgraImage {
        let mut img = BgraImage::new(w, h);
        let stride = img.stride();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let v = if x % 2 == 0 { 255 } else { 0 };
                let i = y * stride + x * 4;
                img.pixels_mut()[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        img
    }

    #[test]
    fn sample_repeats_the_edges() {
        let img = BgraImage::filled(2, 2, Color::WHITE);
        let s = sample_clamped(&img, PixelRect::new(-3, -3, 8, 8));
        assert_eq!((s.width(), s.height()), (8, 8));
        assert!(
            s.pixels()
                .chunks_exact(4)
                .all(|p| p == [255, 255, 255, 255])
        );
    }

    #[test]
    fn gaussian_keeps_a_flat_colour_and_smooths_stripes() {
        let flat = BgraImage::filled(10, 10, Color::from_rgb(10, 20, 30));
        assert_eq!(gaussian(&flat, 5.0), flat);

        let blurred = gaussian(&striped(20, 4), 6.0);
        let mid = blurred.pixel(10, 2).unwrap();
        assert!(
            (100..=155).contains(&mid.r),
            "stripes average to grey, got {}",
            mid.r
        );
        assert_eq!(mid.a, 255);
    }

    #[test]
    fn gaussian_under_one_pixel_is_a_no_op() {
        let img = striped(4, 4);
        assert_eq!(gaussian(&img, 0.5), img);
    }

    #[test]
    fn mosaic_paints_block_averages() {
        let m = mosaic(&striped(4, 4), 2.0);
        // every 2x2 block holds one white and one black column: grey
        for p in m.pixels().chunks_exact(4) {
            assert_eq!(p, [128, 128, 128, 255]);
        }
    }

    #[test]
    fn mosaic_block_is_held_to_the_shorter_side() {
        let m = mosaic(&striped(6, 2), 50.0);
        // block 2: still per-2x2 averages, not one block for the whole image
        assert_eq!(m.pixel(0, 0), m.pixel(2, 0));
    }

    #[test]
    fn region_has_the_area_size() {
        let src = striped(30, 30);
        for kind in [BlurKind::Gaussian, BlurKind::Mosaic] {
            let r = region(
                &src,
                PixelRect::new(25, 25, 12, 7),
                BlurSpec {
                    kind,
                    strength: 4.0,
                },
            );
            assert_eq!((r.width(), r.height()), (12, 7), "{kind:?}");
        }
    }

    #[test]
    fn box_sizes_are_odd_and_grow_with_sigma() {
        let small = box_sizes(1.0);
        let big = box_sizes(8.0);
        assert!(small.iter().chain(big.iter()).all(|s| s % 2 == 1));
        assert!(big[0] > small[0]);
    }
}
