//! A CPU bitmap: premultiplied BGRA, 8 bits a channel, rows packed with no padding.
//!
//! It is the format GDI captures, WIC decodes to (`GUID_WICPixelFormat32bppPBGRA`) and
//! Direct2D draws (`DXGI_FORMAT_B8G8R8A8_UNORM`, premultiplied), so pixels move between
//! them without conversion. Shared between pins, the snip history and the clipboard via
//! `Arc<BgraImage>`.

use crate::color::Color;
use crate::geom::PixelRect;

#[derive(Clone, PartialEq, Eq)]
pub struct BgraImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl std::fmt::Debug for BgraImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BgraImage({}x{})", self.width, self.height)
    }
}

impl BgraImage {
    /// A fully transparent image.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    /// Wrap premultiplied BGRA bytes; `None` when the length is not `width * height * 4`.
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        (pixels.len() == width as usize * height as usize * 4).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// An image of one opaque or translucent colour.
    pub fn filled(width: u32, height: u32, color: Color) -> Self {
        let px = premultiply(color);
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            pixels.extend_from_slice(&px);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn stride(&self) -> usize {
        self.width as usize * 4
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// Bytes held, for memory budgets.
    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The straight-alpha colour of a pixel, or `None` outside the image.
    pub fn pixel(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return None;
        }
        let i = y as usize * self.stride() + x as usize * 4;
        let [b, g, r, a] = [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ];
        Some(unpremultiply(b, g, r, a))
    }

    /// A copy of the part inside `area` (clipped to the image); `None` when nothing of it
    /// is inside.
    pub fn crop(&self, area: PixelRect) -> Option<BgraImage> {
        let bounds = PixelRect::new(0, 0, self.width as i32, self.height as i32);
        let r = bounds.intersect(&area)?;
        let mut out = Vec::with_capacity(r.width as usize * r.height as usize * 4);
        for row in r.y..r.bottom() {
            let start = row as usize * self.stride() + r.x as usize * 4;
            out.extend_from_slice(&self.pixels[start..start + r.width as usize * 4]);
        }
        Some(BgraImage {
            width: r.width as u32,
            height: r.height as u32,
            pixels: out,
        })
    }

    /// The same pixels with every alpha forced to 255 (screen captures are opaque, but GDI
    /// leaves alpha 0 on some drivers).
    pub fn make_opaque(&mut self) {
        for px in self.pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }
}

/// Premultiplied BGRA bytes of a straight-alpha colour.
pub fn premultiply(c: Color) -> [u8; 4] {
    let a = c.a as u32;
    let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
    [m(c.b), m(c.g), m(c.r), c.a]
}

/// The straight-alpha colour of premultiplied BGRA bytes.
pub fn unpremultiply(b: u8, g: u8, r: u8, a: u8) -> Color {
    if a == 0 {
        return Color::from_argb(0, 0, 0, 0);
    }
    if a == 255 {
        return Color::from_argb(255, r, g, b);
    }
    let u = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
    Color::from_argb(a, u(r), u(g), u(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_pixels_checks_the_length() {
        assert!(BgraImage::from_pixels(2, 2, vec![0; 16]).is_some());
        assert!(BgraImage::from_pixels(2, 2, vec![0; 15]).is_none());
    }

    #[test]
    fn crop_clips_to_the_image() {
        let img = BgraImage::filled(4, 4, Color::WHITE);
        let c = img.crop(PixelRect::new(2, 2, 10, 10)).unwrap();
        assert_eq!((c.width(), c.height()), (2, 2));
        assert!(img.crop(PixelRect::new(5, 5, 1, 1)).is_none());
    }

    #[test]
    fn premultiply_round_trips_opaque_and_half() {
        let c = Color::from_argb(255, 10, 20, 30);
        let [b, g, r, a] = premultiply(c);
        assert_eq!(unpremultiply(b, g, r, a), c);
        let half = Color::from_argb(128, 255, 0, 0);
        let [b, g, r, a] = premultiply(half);
        assert_eq!(unpremultiply(b, g, r, a), half);
    }

    #[test]
    fn pixel_reads_straight_alpha() {
        let img = BgraImage::filled(1, 1, Color::from_rgb(1, 2, 3));
        assert_eq!(img.pixel(0, 0), Some(Color::from_rgb(1, 2, 3)));
        assert_eq!(img.pixel(1, 0), None);
    }
}
