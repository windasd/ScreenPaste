//! Reads a colour value from text, as the paste hotkey turns one on the clipboard into a
//! colour card (Snipaste; C# `ColorText.cs`): `#RGB`, `#RRGGBB`, `#AARRGGBB`,
//! `RGB(r, g, b)`, a bare `r, g, b`, and the loupe's own `HSV(h, s%, v%)`
//! ([`crate::editor::color_format`]), in any case and spacing. The whole text must be the
//! value, so a sentence that mentions a colour stays text.

use crate::color::Color;
use crate::editor::color_format::round_half_even;
use crate::editor::handle_geometry::clamp;

const MAX_HUE: u32 = 360;
const MAX_PERCENT: u32 = 100;

/// The colour `text` holds, or `None` when it is not (only) a colour value.
pub fn parse(text: &str) -> Option<Color> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(digits) = s.strip_prefix('#') {
        return parse_hex(digits);
    }

    match function(s) {
        Some((Function::Rgb, args)) => parse_rgb(args),
        Some((Function::Hsv, args)) => parse_hsv(args),
        None => parse_rgb(s),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Function {
    Rgb,
    Hsv,
}

/// `rgb(...)` or `hsv(...)` in any case, with blanks allowed before the parenthesis and no
/// parenthesis inside: the function and its arguments (C# regex
/// `^(?<name>rgb|hsv)\s*\((?<args>[^()]*)\)$`, ignoring case).
fn function(s: &str) -> Option<(Function, &str)> {
    let name = s.get(..3)?;
    let kind = if name.eq_ignore_ascii_case("rgb") {
        Function::Rgb
    } else if name.eq_ignore_ascii_case("hsv") {
        Function::Hsv
    } else {
        return None;
    };
    let args = s[3..].trim_start().strip_prefix('(')?.strip_suffix(')')?;
    (!args.contains(['(', ')'])).then_some((kind, args))
}

/// 3, 6 or 8 hex digits after the '#'.
fn parse_hex(digits: &str) -> Option<Color> {
    if !matches!(digits.len(), 3 | 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let expanded: String = match digits.len() {
        3 => std::iter::once("FF".to_owned())
            .chain(digits.chars().map(|c| c.to_string().repeat(2)))
            .collect(),
        6 => format!("FF{digits}"),
        _ => digits.to_owned(),
    };
    let argb = u32::from_str_radix(&expanded, 16).ok()?;
    let [a, r, g, b] = argb.to_be_bytes();
    Some(Color::from_argb(a, r, g, b))
}

/// "r, g, b": three whole numbers 0-255.
fn parse_rgb(args: &str) -> Option<Color> {
    let parts = components::<3>(args)?;
    let byte = |part: &str| whole_number(part).and_then(|v| u8::try_from(v).ok());
    Some(Color::from_rgb(
        byte(parts[0])?,
        byte(parts[1])?,
        byte(parts[2])?,
    ))
}

/// "h, s%, v%": a hue in whole degrees below 360, then saturation and value in whole
/// percent (the % signs may be left out).
fn parse_hsv(args: &str) -> Option<Color> {
    let parts = components::<3>(args)?;
    let hue = whole_number(parts[0]).filter(|h| *h < MAX_HUE)?;
    let saturation = percent(parts[1])?;
    let value = percent(parts[2])?;
    Some(from_hsv(
        hue,
        f64::from(saturation) / f64::from(MAX_PERCENT),
        f64::from(value) / f64::from(MAX_PERCENT),
    ))
}

fn percent(part: &str) -> Option<u32> {
    let digits = part.strip_suffix('%').map_or(part, str::trim_end);
    whole_number(digits).filter(|v| *v <= MAX_PERCENT)
}

/// Digits only, no sign or blanks (C# `NumberStyles.None`), within an `int`.
fn whole_number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>()
        .ok()
        .filter(|v| i32::try_from(*v).is_ok())
}

/// Exactly `N` comma-separated, trimmed, non-empty parts.
fn components<const N: usize>(args: &str) -> Option<[&str; N]> {
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    parts.try_into().ok()
}

fn from_hsv(hue: u32, saturation: f64, value: f64) -> Color {
    let c = value * saturation;
    let x = c * (1.0 - ((f64::from(hue) / 60.0) % 2.0 - 1.0).abs());
    let m = value - c;
    let (r, g, b) = match hue / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::from_rgb(to_byte(r + m), to_byte(g + m), to_byte(b + m))
}

fn to_byte(unit: f64) -> u8 {
    // In 0..=255 after the clamp, so the cast cannot truncate.
    round_half_even(clamp(unit, 0.0, 1.0) * 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::color_format::{ColorFormatKind, format};

    // Ported from ColorTextTests.cs. C# null rows have no &str equivalent; the empty and
    // blank rows cover them.

    fn parsed(text: &str) -> Color {
        parse(text).unwrap_or_else(|| panic!("'{text}' should parse"))
    }

    // ------------------------------------------------------------ hex ---

    #[test]
    fn hex_reads_every_length() {
        for (text, a, r, g, b) in [
            ("#3DA9FC", 0xFF, 0x3D, 0xA9, 0xFC),
            ("#3da9fc", 0xFF, 0x3D, 0xA9, 0xFC),
            ("#F00", 0xFF, 0xFF, 0x00, 0x00),
            ("#abc", 0xFF, 0xAA, 0xBB, 0xCC),
            ("#803DA9FC", 0x80, 0x3D, 0xA9, 0xFC),
            ("  #3DA9FC \r\n", 0xFF, 0x3D, 0xA9, 0xFC),
        ] {
            assert_eq!(parsed(text), Color::from_argb(a, r, g, b), "{text:?}");
        }
    }

    #[test]
    fn hex_rejects_other_lengths_and_digits() {
        for text in [
            "#",
            "#12",
            "#1234",
            "#12345",
            "#1234567",
            "#123456789",
            "#GGHHII",
            "# 3DA9FC",
            "3DA9FC", // without the # it could be a word: "decade", "facade"
            "#3DA9FC is blue",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    // ------------------------------------------------------------ rgb ---

    #[test]
    fn rgb_reads_the_function_and_the_bare_triple() {
        for text in [
            "RGB(61, 169, 252)",
            "rgb(61,169,252)",
            "Rgb( 61 , 169 , 252 )",
            "61, 169, 252",
            "61,169,252",
            "  61 ,169,  252  ",
        ] {
            assert_eq!(parsed(text), Color::from_rgb(61, 169, 252), "{text:?}");
        }
    }

    #[test]
    fn rgb_reads_the_extremes() {
        assert_eq!(parsed("0,0,0"), Color::from_rgb(0, 0, 0));
        assert_eq!(parsed("RGB(255, 255, 255)"), Color::from_rgb(255, 255, 255));
    }

    #[test]
    fn rgb_rejects_out_of_range_and_malformed_triples() {
        for text in [
            "256, 0, 0",
            "RGB(0, -1, 0)",
            "1, 2",
            "1, 2, 3, 4",
            "1.5, 2, 3",
            "1,,2,3",
            "RGB(1, 2, 3",
            "RGB 1, 2, 3",
            "a, b, c",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    // ------------------------------------------------------------ hsv ---

    #[test]
    fn hsv_reads_what_the_loupe_copies() {
        let blue = Color::from_rgb(0x3D, 0xA9, 0xFC);
        let text = format(blue, ColorFormatKind::Hsv); // HSV(206, 76%, 99%)

        let parsed = parsed(&text);

        assert!(parsed.r.abs_diff(0x3D) <= 3, "{parsed:?}");
        assert!(parsed.g.abs_diff(0xA9) <= 3, "{parsed:?}");
        assert!(parsed.b.abs_diff(0xFC) <= 3, "{parsed:?}");
    }

    #[test]
    fn hsv_reads_percent_or_plain_numbers() {
        for (text, r, g, b) in [
            ("HSV(0, 100%, 100%)", 255, 0, 0),
            ("hsv(120,100,100)", 0, 255, 0),
            ("HSV(0, 0%, 0%)", 0, 0, 0),
            ("HSV(60, 100%, 100%)", 255, 255, 0),
            ("HSV(180, 100%, 100%)", 0, 255, 255),
            ("HSV(240, 100%, 100%)", 0, 0, 255),
            ("HSV(300, 100%, 100%)", 255, 0, 255),
            ("HSV(0, 0%, 100%)", 255, 255, 255),
        ] {
            assert_eq!(parsed(text), Color::from_rgb(r, g, b), "{text:?}");
        }
    }

    #[test]
    fn hsv_rejects_out_of_range_values() {
        for text in ["HSV(360, 50%, 50%)", "HSV(10, 101%, 50%)", "HSV(10, 50%)"] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    // ------------------------------------------------------------ not colours ---

    #[test]
    fn ordinary_text_is_not_a_colour() {
        for text in [
            "",
            "   ",
            "red",
            "The sky is #3DA9FC today.",
            "Meet at 10, 20 or 30 minutes past.",
            "RGB(61, 169, 252) and more",
            "#3DA9FC\n#FF0000",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }
}
