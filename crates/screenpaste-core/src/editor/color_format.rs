//! How the loupe writes a pixel colour (C# `ColorFormat.cs`). The C key copies exactly
//! what [`format`] produces, so the readout and the clipboard never disagree. Alpha is
//! ignored: screen pixels are opaque.

use crate::color::Color;

/// A Shift tap cycles through these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorFormatKind {
    /// `#3DA9FC`
    #[default]
    Hex,
    /// `RGB(61, 169, 252)`
    Rgb,
    /// `HSV(206, 76%, 99%)`
    Hsv,
}

impl ColorFormatKind {
    pub fn next(self) -> ColorFormatKind {
        match self {
            ColorFormatKind::Hex => ColorFormatKind::Rgb,
            ColorFormatKind::Rgb => ColorFormatKind::Hsv,
            ColorFormatKind::Hsv => ColorFormatKind::Hex,
        }
    }
}

pub fn format(c: Color, kind: ColorFormatKind) -> String {
    match kind {
        ColorFormatKind::Rgb => format!("RGB({}, {}, {})", c.r, c.g, c.b),
        ColorFormatKind::Hsv => format_hsv(c),
        ColorFormatKind::Hex => format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b),
    }
}

/// Hue in whole degrees (0-359), saturation and value in whole percent.
fn format_hsv(c: Color) -> String {
    let (r, g, b) = (c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0);
    let max = r.max(g.max(b));
    let min = r.min(g.min(b));
    let delta = max - min;

    let mut hue = 0.0;
    if delta > 0.0 {
        hue = if max == r {
            60.0 * ((((g - b) / delta) % 6.0 + 6.0) % 6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
    }

    // C# Math.Round rounds half to even.
    let h = round_half_even(hue) as i64 % 360; // 359.8 rounds to 360, which is 0
    let s = round_half_even(if max == 0.0 { 0.0 } else { delta / max * 100.0 }) as i64;
    let v = round_half_even(max * 100.0) as i64;
    format!("HSV({h}, {s}%, {v}%)")
}

/// `Math.Round(double)`: to the nearest integer, ties to even.
pub fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from ColorFormatTests.cs.
    #[test]
    fn next_cycles_hex_rgb_hsv() {
        assert_eq!(ColorFormatKind::Hex.next(), ColorFormatKind::Rgb);
        assert_eq!(ColorFormatKind::Rgb.next(), ColorFormatKind::Hsv);
        assert_eq!(ColorFormatKind::Hsv.next(), ColorFormatKind::Hex);
    }

    #[test]
    fn formats_each_kind() {
        let c = Color::from_rgb(61, 169, 252);
        assert_eq!(format(c, ColorFormatKind::Hex), "#3DA9FC");
        assert_eq!(format(c, ColorFormatKind::Rgb), "RGB(61, 169, 252)");
        assert_eq!(format(c, ColorFormatKind::Hsv), "HSV(206, 76%, 99%)");
    }

    #[test]
    fn hsv_of_greys_and_primaries() {
        assert_eq!(format(Color::BLACK, ColorFormatKind::Hsv), "HSV(0, 0%, 0%)");
        assert_eq!(
            format(Color::WHITE, ColorFormatKind::Hsv),
            "HSV(0, 0%, 100%)"
        );
        assert_eq!(
            format(Color::from_rgb(255, 0, 0), ColorFormatKind::Hsv),
            "HSV(0, 100%, 100%)"
        );
        assert_eq!(
            format(Color::from_rgb(0, 255, 0), ColorFormatKind::Hsv),
            "HSV(120, 100%, 100%)"
        );
        assert_eq!(
            format(Color::from_rgb(0, 0, 255), ColorFormatKind::Hsv),
            "HSV(240, 100%, 100%)"
        );
    }

    #[test]
    fn alpha_is_ignored() {
        let c = Color::from_argb(0x10, 1, 2, 3);
        assert_eq!(format(c, ColorFormatKind::Hex), "#010203");
    }

    #[test]
    fn rounding_is_bankers() {
        assert_eq!(round_half_even(0.5), 0.0);
        assert_eq!(round_half_even(1.5), 2.0);
        assert_eq!(round_half_even(2.5), 2.0);
        assert_eq!(round_half_even(2.6), 3.0);
    }
}
