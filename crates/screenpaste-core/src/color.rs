//! An sRGB colour with straight (not premultiplied) alpha, like WPF's `Color`.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Color {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color::from_argb(0, 255, 255, 255);
    pub const BLACK: Color = Color::from_rgb(0, 0, 0);
    pub const WHITE: Color = Color::from_rgb(255, 255, 255);

    pub const fn from_argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self { a, r, g, b }
    }

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self { a: 255, r, g, b }
    }

    /// The same colour at another alpha.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// The same colour with its alpha multiplied by `opacity` (0..=1), rounded.
    pub fn with_opacity(self, opacity: f64) -> Self {
        let a = (self.a as f64 * opacity.clamp(0.0, 1.0)).round() as u8;
        self.with_alpha(a)
    }

    /// `#AARRGGBB` in upper case, as WPF's `Color.ToString()` writes it and settings.json
    /// stores it.
    pub fn to_hex_argb(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
    }

    /// The four channels as 0..=1 floats in r, g, b, a order (for Direct2D).
    pub fn to_f32_rgba(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    /// The colour as a GDI `COLORREF` (0x00BBGGRR); alpha is dropped.
    pub const fn to_colorref(self) -> u32 {
        (self.b as u32) << 16 | (self.g as u32) << 8 | self.r as u32
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex_argb())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_argb_upper_case() {
        assert_eq!(
            Color::from_argb(0xFF, 0xFF, 0x3B, 0x30).to_hex_argb(),
            "#FFFF3B30"
        );
    }

    #[test]
    fn opacity_scales_alpha() {
        assert_eq!(Color::from_rgb(1, 2, 3).with_opacity(0.5).a, 128);
        assert_eq!(Color::WHITE.with_opacity(2.0).a, 255);
    }

    #[test]
    fn colorref_is_bgr() {
        assert_eq!(Color::from_rgb(0x11, 0x22, 0x33).to_colorref(), 0x0033_2211);
    }
}
