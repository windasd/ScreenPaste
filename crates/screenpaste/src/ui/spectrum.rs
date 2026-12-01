//! The colour picker's arithmetic: HSV and RGB, the pixels of the saturation/value square,
//! the hue bar and the checkerboard-backed preview, and reading a hex entry. Pure, so it is
//! unit tested; the picker blits the pixels with GDI.

use screenpaste_core::color::Color;

/// Hue in degrees (0..360), saturation and value (0..=1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsv {
    pub h: f64,
    pub s: f64,
    pub v: f64,
}

impl Hsv {
    /// The opaque colour.
    pub fn to_rgb(self) -> Color {
        let h = self.h.rem_euclid(360.0) / 60.0;
        let s = self.s.clamp(0.0, 1.0);
        let v = self.v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let byte = |f: f64| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Color::from_rgb(byte(r), byte(g), byte(b))
    }

    /// `c` as HSV; a grey keeps hue `keep_hue` (it has none of its own).
    pub fn from_rgb(c: Color, keep_hue: f64) -> Hsv {
        let (r, g, b) = (c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let h = if d == 0.0 {
            keep_hue
        } else if max == r {
            60.0 * ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        Hsv {
            h,
            s: if max == 0.0 { 0.0 } else { d / max },
            v: max,
        }
    }
}

/// A pixel for a 32-bit DIB: 0x00RRGGBB.
pub fn pixel(c: Color) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

/// The square for `hue`, `w` x `h`, top-down: saturation grows to the right, value upward.
pub fn sv_pixels(hue: f64, w: usize, h: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let v = 1.0 - y as f64 / (h.max(2) - 1) as f64;
        for x in 0..w {
            let s = x as f64 / (w.max(2) - 1) as f64;
            out.push(pixel(Hsv { h: hue, s, v }.to_rgb()));
        }
    }
    out
}

/// The hue bar, `w` x `h`, top-down: red at the top through the hues back to red.
pub fn hue_pixels(w: usize, h: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let hue = 360.0 * y as f64 / h.max(1) as f64;
        let p = pixel(
            Hsv {
                h: hue,
                s: 1.0,
                v: 1.0,
            }
            .to_rgb(),
        );
        out.extend(std::iter::repeat_n(p, w));
    }
    out
}

/// The light and dark squares of the transparency checkerboard (C# `Theme.SwatchBrush`).
const CHECK_LIGHT: Color = Color::WHITE;
const CHECK_DARK: Color = Color::from_rgb(0xC8, 0xC8, 0xC8);

/// `c` (with its alpha) over a checkerboard of `cell` px squares, `w` x `h`.
pub fn swatch_pixels(c: Color, w: usize, h: usize, cell: usize) -> Vec<u32> {
    let cell = cell.max(1);
    let light = pixel(blend(c, CHECK_LIGHT));
    let dark = pixel(blend(c, CHECK_DARK));
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            out.push(if (x / cell + y / cell) % 2 == 0 {
                light
            } else {
                dark
            });
        }
    }
    out
}

/// `over` (straight alpha) composited onto the opaque `under`.
pub fn blend(over: Color, under: Color) -> Color {
    let a = over.a as f64 / 255.0;
    let ch = |o: u8, u: u8| (o as f64 * a + u as f64 * (1.0 - a)).round() as u8;
    Color::from_rgb(
        ch(over.r, under.r),
        ch(over.g, under.g),
        ch(over.b, under.b),
    )
}

/// "#RGB", "#RRGGBB" or "#AARRGGBB", with or without the '#'; the alpha is dropped (the
/// opacity is its own control, C# `TryParseHex`).
pub fn parse_hex(text: &str) -> Option<Color> {
    let s = text.trim().trim_start_matches('#');
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let six = match s.len() {
        3 => s.chars().flat_map(|c| [c, c]).collect(),
        6 => s.to_owned(),
        8 => s[2..].to_owned(),
        _ => return None,
    };
    let rgb = u32::from_str_radix(&six, 16).ok()?;
    Some(Color::from_rgb(
        (rgb >> 16) as u8,
        (rgb >> 8) as u8,
        rgb as u8,
    ))
}

/// "#RRGGBB".
pub fn hex(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primaries_round_trip() {
        for c in [
            Color::from_rgb(255, 0, 0),
            Color::from_rgb(0, 255, 0),
            Color::from_rgb(0, 0, 255),
            Color::from_rgb(0x3D, 0xA9, 0xFC),
            Color::from_rgb(0xFF, 0xEB, 0x3B),
        ] {
            assert_eq!(Hsv::from_rgb(c, 0.0).to_rgb(), c);
        }
    }

    #[test]
    fn hsv_of_known_colours() {
        let red = Hsv::from_rgb(Color::from_rgb(255, 0, 0), 0.0);
        assert_eq!((red.h, red.s, red.v), (0.0, 1.0, 1.0));
        let blue = Hsv::from_rgb(Color::from_rgb(0, 0, 255), 0.0);
        assert_eq!(blue.h, 240.0);
    }

    #[test]
    fn a_grey_keeps_the_hue_it_had() {
        let grey = Hsv::from_rgb(Color::from_rgb(128, 128, 128), 200.0);
        assert_eq!(grey.h, 200.0);
        assert_eq!(grey.s, 0.0);
    }

    #[test]
    fn the_square_runs_white_to_hue_to_black() {
        let px = sv_pixels(0.0, 3, 3);
        assert_eq!(px[0], 0xFF_FF_FF); // top-left: no saturation, full value
        assert_eq!(px[2], 0xFF_00_00); // top-right: red
        assert_eq!(px[6], 0); // bottom-left: black
    }

    #[test]
    fn the_hue_bar_starts_red() {
        let px = hue_pixels(2, 6);
        assert_eq!(px.len(), 12);
        assert_eq!(px[0], 0xFF_00_00);
        assert_eq!(px[4], 0x00_FF_00); // a third of the way: green
    }

    #[test]
    fn a_translucent_swatch_shows_the_checkerboard() {
        let px = swatch_pixels(Color::from_argb(0, 0, 0, 0), 4, 1, 2);
        assert_eq!(px, vec![0xFF_FF_FF, 0xFF_FF_FF, 0xC8_C8_C8, 0xC8_C8_C8]);
        let opaque = swatch_pixels(Color::from_rgb(1, 2, 3), 2, 2, 1);
        assert!(opaque.iter().all(|&p| p == 0x01_02_03));
    }

    #[test]
    fn hex_entry_forms() {
        assert_eq!(
            parse_hex("#3DA9FC"),
            Some(Color::from_rgb(0x3D, 0xA9, 0xFC))
        );
        assert_eq!(parse_hex("fa0"), Some(Color::from_rgb(0xFF, 0xAA, 0x00)));
        assert_eq!(
            parse_hex("#80112233"),
            Some(Color::from_rgb(0x11, 0x22, 0x33))
        );
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GGHHII"), None);
        assert_eq!(hex(Color::from_rgb(0x0A, 0xB0, 0xFF)), "#0AB0FF");
    }
}
