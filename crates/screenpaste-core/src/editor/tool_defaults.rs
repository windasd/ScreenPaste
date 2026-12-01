//! The capture toolbar's settings as a capture starts with them
//! ([`ToolDefaults::from_settings`]: read from settings.json, each size held to its slider's
//! range, anything unreadable back to its default) and as it leaves them
//! ([`ToolDefaults::write_to`]), so the next capture starts where this one ended; the
//! Settings window edits the same values (C# `ToolDefaults.cs`). Comparing what a capture
//! started with and ends with tells whether there is anything to save. Pure, so it is unit
//! tested.

use std::sync::LazyLock;

use crate::color::Color;
use crate::editor::pen_size_step::{self, OPACITY_RANGE};
use crate::editor::tool_kind::{BlurKind, ShapeKind, ToolKind};
use crate::rendering::magnify_geometry::{MAX_ZOOM, MIN_ZOOM};
use crate::settings::app_settings::AppSettings;

/// The factory settings, which every unreadable value falls back to.
static FACTORY: LazyLock<AppSettings> = LazyLock::new(AppSettings::default);

/// Declares the struct and [`ToolDefaults::merge`] from one field list, so merging can never
/// miss a field (the C# merge walked the properties by reflection).
macro_rules! tool_defaults {
    ($(#[$meta:meta])* pub struct $name:ident { $($field:ident: $ty:ty,)* }) => {
        $(#[$meta])*
        pub struct $name {
            $(pub $field: $ty,)*
        }

        impl $name {
            /// The values `edited` changed from `start`, on top of `current`: what a capture
            /// or the Settings window saves, so neither puts back what the other saved
            /// meanwhile.
            pub fn merge(start: &$name, edited: &$name, current: &$name) -> $name {
                $name {
                    $($field: if start.$field != edited.$field {
                        edited.$field.clone()
                    } else {
                        current.$field.clone()
                    },)*
                }
            }
        }
    };
}

tool_defaults! {
    /// The capture toolbar's settings (see the module docs).
    #[derive(Debug, Clone, PartialEq)]
    pub struct ToolDefaults {
        pen_width: f64,
        pen_opacity: f64,
        pen_color: Color,

        highlighter_width: f64,
        highlighter_opacity: f64,
        highlighter_color: Color,

        blur_kind: BlurKind,
        gaussian_strength: f64,
        mosaic_strength: f64,

        text_font: String,
        text_size: f64,
        text_color: Color,
        text_bold: bool,
        text_italic: bool,
        text_strikethrough: bool,

        shape_kind: ShapeKind,
        shape_filled: bool,
        shape_color: Color,
        shape_width: f64,

        line_width: f64,
        line_color: Color,
        line_arrow_start: bool,
        line_arrow_end: bool,

        number_size: f64,
        eraser_width: f64,

        magnify_shape: ShapeKind,
        magnify_zoom: f64,
        magnify_border_width: f64,
        magnify_border_color: Color,
        magnify_connector: bool,
        magnify_shadow: bool,
        magnify_smooth: bool,
        magnify_include_annotations: bool,
    }
}

impl ToolDefaults {
    pub fn from_settings(s: &AppSettings) -> ToolDefaults {
        let f = &*FACTORY;
        ToolDefaults {
            pen_width: size(ToolKind::MarkerPen, s.pen_width, f.pen_width),
            pen_opacity: opacity(s.pen_opacity, f.pen_opacity),
            pen_color: color_of(&s.pen_color, &f.pen_color),
            highlighter_width: size(
                ToolKind::Highlighter,
                s.highlighter_width,
                f.highlighter_width,
            ),
            highlighter_opacity: opacity(s.highlighter_opacity, f.highlighter_opacity),
            highlighter_color: color_of(&s.highlighter_color, &f.highlighter_color),
            blur_kind: BlurKind::parse(&s.blur_kind).unwrap_or(BlurKind::Gaussian),
            gaussian_strength: size(ToolKind::Blur, s.gaussian_strength, f.gaussian_strength),
            mosaic_strength: size(ToolKind::Blur, s.mosaic_strength, f.mosaic_strength),
            text_font: match s.text_font.trim() {
                "" => f.text_font.clone(),
                font => font.to_owned(),
            },
            text_size: size(ToolKind::Text, s.text_size, f.text_size),
            text_color: color_of(&s.text_color, &f.text_color),
            text_bold: s.text_bold,
            text_italic: s.text_italic,
            text_strikethrough: s.text_strikethrough,
            shape_kind: ShapeKind::parse(&s.shape_kind).unwrap_or(ShapeKind::Rectangle),
            shape_filled: s.shape_filled,
            shape_color: color_of(&s.shape_color, &f.shape_color),
            shape_width: size(ToolKind::Shape, s.shape_width, f.shape_width),
            line_width: size(ToolKind::Line, s.line_width, f.line_width),
            line_color: color_of(&s.line_color, &f.line_color),
            line_arrow_start: s.line_arrow_start,
            line_arrow_end: s.line_arrow_end,
            number_size: size(ToolKind::Number, s.number_size, f.number_size),
            eraser_width: size(ToolKind::Eraser, s.eraser_width, f.eraser_width),
            magnify_shape: ShapeKind::parse(&s.magnify_shape)
                .unwrap_or(ShapeKind::RoundedRectangle),
            magnify_zoom: clamp_finite(s.magnify_zoom, MIN_ZOOM, MAX_ZOOM, f.magnify_zoom),
            magnify_border_width: size(
                ToolKind::Magnify,
                s.magnify_border_width,
                f.magnify_border_width,
            ),
            magnify_border_color: color_of(&s.magnify_border_color, &f.magnify_border_color),
            magnify_connector: s.magnify_connector,
            magnify_shadow: s.magnify_shadow,
            magnify_smooth: s.magnify_smooth,
            magnify_include_annotations: s.magnify_include_annotations,
        }
    }

    pub fn write_to(&self, s: &mut AppSettings) {
        s.pen_width = self.pen_width;
        s.pen_opacity = self.pen_opacity;
        s.pen_color = hex(self.pen_color);
        s.highlighter_width = self.highlighter_width;
        s.highlighter_opacity = self.highlighter_opacity;
        s.highlighter_color = hex(self.highlighter_color);
        s.blur_kind = self.blur_kind.name().to_owned();
        s.gaussian_strength = self.gaussian_strength;
        s.mosaic_strength = self.mosaic_strength;
        s.text_font = self.text_font.clone();
        s.text_size = self.text_size;
        s.text_color = hex(self.text_color);
        s.text_bold = self.text_bold;
        s.text_italic = self.text_italic;
        s.text_strikethrough = self.text_strikethrough;
        s.shape_kind = self.shape_kind.name().to_owned();
        s.shape_filled = self.shape_filled;
        s.shape_color = hex(self.shape_color);
        s.shape_width = self.shape_width;
        s.line_width = self.line_width;
        s.line_color = hex(self.line_color);
        s.line_arrow_start = self.line_arrow_start;
        s.line_arrow_end = self.line_arrow_end;
        s.number_size = self.number_size;
        s.eraser_width = self.eraser_width;
        s.magnify_shape = self.magnify_shape.name().to_owned();
        s.magnify_zoom = self.magnify_zoom;
        s.magnify_border_width = self.magnify_border_width;
        s.magnify_border_color = hex(self.magnify_border_color);
        s.magnify_connector = self.magnify_connector;
        s.magnify_shadow = self.magnify_shadow;
        s.magnify_smooth = self.magnify_smooth;
        s.magnify_include_annotations = self.magnify_include_annotations;
    }
}

/// "#AARRGGBB", as settings.json writes a colour.
pub fn hex(c: Color) -> String {
    c.to_hex_argb()
}

/// A colour from settings.json text, or `fallback`'s when it is not one. Reads the hex
/// forms WPF's `ColorConverter` reads: `#RGB`, `#ARGB`, `#RRGGBB` and `#AARRGGBB`.
pub fn color_of(text: &str, fallback: &str) -> Color {
    parse_hex_color(text)
        .or_else(|| parse_hex_color(fallback))
        .unwrap_or_default()
}

fn parse_hex_color(text: &str) -> Option<Color> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    // A short form's digit stands for itself repeated: 0xF is 0xFF.
    let nibble = |shift: u32| ((value >> shift) & 0xF) as u8 * 17;
    let byte = |shift: u32| ((value >> shift) & 0xFF) as u8;
    match digits.len() {
        3 => Some(Color::from_rgb(nibble(8), nibble(4), nibble(0))),
        4 => Some(Color::from_argb(
            nibble(12),
            nibble(8),
            nibble(4),
            nibble(0),
        )),
        6 => Some(Color::from_rgb(byte(16), byte(8), byte(0))),
        8 => Some(Color::from_argb(byte(24), byte(16), byte(8), byte(0))),
        _ => None,
    }
}

/// A width, size or strength held to the tool's slider ([`pen_size_step::range_of`]).
fn size(tool: ToolKind, value: f64, fallback: f64) -> f64 {
    pen_size_step::range_of(tool).map_or(fallback, |range| {
        clamp_finite(value, range.min, range.max, fallback)
    })
}

fn opacity(value: f64, fallback: f64) -> f64 {
    clamp_finite(value, OPACITY_RANGE.min, OPACITY_RANGE.max, fallback)
}

fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from ToolDefaultsTests.cs.

    const RED: Color = Color::from_argb(0xFF, 0xFF, 0x3B, 0x30);
    const LIME: Color = Color::from_rgb(0x00, 0xFF, 0x00);
    const BLUE: Color = Color::from_rgb(0x00, 0x00, 0xFF);

    #[test]
    fn fresh_settings_give_the_toolbars_defaults() {
        let d = ToolDefaults::from_settings(&AppSettings::default());

        assert_eq!(d.pen_width, 4.0);
        assert_eq!(d.pen_opacity, 1.0);
        assert_eq!(d.pen_color, RED);
        assert_eq!(d.highlighter_width, 18.0);
        assert_eq!(d.highlighter_opacity, 0.45);
        assert_eq!(d.blur_kind, BlurKind::Gaussian);
        assert_eq!(d.gaussian_strength, 12.0);
        assert_eq!(d.mosaic_strength, 12.0);
        assert_eq!(d.text_font, "Segoe UI");
        assert_eq!(d.text_size, 24.0);
        assert_eq!(d.shape_kind, ShapeKind::Rectangle);
        assert_eq!(d.shape_width, 3.0);
        assert_eq!(d.line_width, 3.0);
        assert!(!d.line_arrow_start);
        assert!(d.line_arrow_end);
        assert_eq!(d.number_size, 28.0);
        assert_eq!(d.eraser_width, 16.0);
        assert_eq!(d.magnify_shape, ShapeKind::RoundedRectangle);
        assert_eq!(d.magnify_zoom, 2.5);
        assert_eq!(d.magnify_border_width, 3.0);
        assert!(d.magnify_connector);
    }

    #[test]
    fn sizes_outside_their_sliders_are_held_to_their_ranges() {
        let d = ToolDefaults::from_settings(&AppSettings {
            pen_width: 100.0,
            highlighter_width: 0.0,
            pen_opacity: 0.0,
            highlighter_opacity: 3.0,
            gaussian_strength: 1.0,
            mosaic_strength: 99.0,
            text_size: 2.0,
            shape_width: 50.0,
            line_width: -4.0,
            number_size: 500.0,
            eraser_width: 1.0,
            magnify_zoom: 50.0,
            magnify_border_width: 40.0,
            ..AppSettings::default()
        });

        assert_eq!(d.pen_width, 40.0);
        assert_eq!(d.highlighter_width, 1.0);
        assert_eq!(d.pen_opacity, 0.1);
        assert_eq!(d.highlighter_opacity, 1.0);
        assert_eq!(d.gaussian_strength, 2.0);
        assert_eq!(d.mosaic_strength, 40.0);
        assert_eq!(d.text_size, 10.0);
        assert_eq!(d.shape_width, 20.0);
        assert_eq!(d.line_width, 1.0);
        assert_eq!(d.number_size, 64.0);
        assert_eq!(d.eraser_width, 4.0);
        assert_eq!(d.magnify_zoom, 10.0);
        assert_eq!(d.magnify_border_width, 12.0);
    }

    #[test]
    fn unreadable_values_fall_back_to_the_defaults() {
        let s = |v: &str| v.to_owned();
        let d = ToolDefaults::from_settings(&AppSettings {
            pen_width: f64::NAN,
            text_size: f64::INFINITY,
            magnify_zoom: f64::NAN,
            blur_kind: s("Pixelate"),
            shape_kind: s("7"),
            magnify_shape: s(""),
            text_font: s("  "),
            pen_color: s("not a colour"),
            highlighter_color: s(""),
            line_color: s("#12"),
            ..AppSettings::default()
        });

        assert_eq!(d.pen_width, 4.0);
        assert_eq!(d.text_size, 24.0);
        assert_eq!(d.magnify_zoom, 2.5);
        assert_eq!(d.blur_kind, BlurKind::Gaussian);
        assert_eq!(d.shape_kind, ShapeKind::Rectangle);
        assert_eq!(d.magnify_shape, ShapeKind::RoundedRectangle);
        assert_eq!(d.text_font, "Segoe UI");
        assert_eq!(d.pen_color, RED);
        assert_eq!(
            d.highlighter_color,
            Color::from_argb(0xFF, 0xFF, 0xEB, 0x3B)
        );
        assert_eq!(d.line_color, RED);
    }

    #[test]
    fn write_to_then_from_gives_the_same_defaults() {
        let d = ToolDefaults {
            pen_width: 9.0,
            pen_color: LIME,
            blur_kind: BlurKind::Mosaic,
            gaussian_strength: 6.0,
            mosaic_strength: 20.0,
            text_font: "Consolas".to_owned(),
            text_size: 40.0,
            text_bold: true,
            shape_kind: ShapeKind::Ellipse,
            shape_filled: true,
            shape_color: Color::from_argb(0x80, 1, 2, 3),
            line_arrow_start: true,
            line_arrow_end: false,
            number_size: 40.0,
            eraser_width: 30.0,
            magnify_shape: ShapeKind::Ellipse,
            magnify_zoom: 4.0,
            magnify_smooth: false,
            ..ToolDefaults::from_settings(&AppSettings::default())
        };
        let mut settings = AppSettings::default();

        d.write_to(&mut settings);

        assert_eq!(ToolDefaults::from_settings(&settings), d);
        assert_eq!(settings.shape_color, "#80010203");
        assert_eq!(settings.blur_kind, "Mosaic");
    }

    #[test]
    fn gaussian_and_mosaic_keep_their_own_strengths() {
        let mut settings = AppSettings::default();

        ToolDefaults {
            gaussian_strength: 8.0,
            mosaic_strength: 24.0,
            ..ToolDefaults::from_settings(&settings)
        }
        .write_to(&mut settings);

        assert_eq!(settings.gaussian_strength, 8.0);
        assert_eq!(settings.mosaic_strength, 24.0);
    }

    #[test]
    fn merge_takes_what_was_edited_on_top_of_the_values_saved_meanwhile() {
        let start = ToolDefaults::from_settings(&AppSettings::default());
        let edited = ToolDefaults {
            pen_width: 10.0,
            blur_kind: BlurKind::Mosaic,
            text_color: BLUE,
            ..start.clone()
        };
        // A capture closed meanwhile.
        let current = ToolDefaults {
            pen_width: 6.0,
            text_size: 40.0,
            ..start.clone()
        };

        let merged = ToolDefaults::merge(&start, &edited, &current);

        assert_eq!(merged.pen_width, 10.0); // edited here: this wins
        assert_eq!(merged.blur_kind, BlurKind::Mosaic);
        assert_eq!(merged.text_color, BLUE);
        assert_eq!(merged.text_size, 40.0); // not edited here: the saved value stays
    }

    #[test]
    fn merge_with_nothing_edited_keeps_the_values_saved_meanwhile() {
        let start = ToolDefaults::from_settings(&AppSettings::default());
        let current = ToolDefaults {
            line_width: 7.0,
            magnify_zoom: 4.0,
            ..start.clone()
        };

        assert_eq!(ToolDefaults::merge(&start, &start, &current), current);
    }

    #[test]
    fn equality_tells_whether_anything_changed() {
        let settings = AppSettings::default();
        let loaded = ToolDefaults::from_settings(&settings);

        assert_eq!(ToolDefaults::from_settings(&settings), loaded);
        assert_ne!(
            ToolDefaults {
                line_width: 4.0,
                ..loaded.clone()
            },
            loaded
        );
        assert_ne!(
            ToolDefaults {
                text_color: BLUE,
                ..loaded.clone()
            },
            loaded
        );
    }

    #[test]
    fn color_of_reads_wpfs_hex_forms() {
        assert_eq!(color_of("#F00", "#FF000000"), Color::from_rgb(255, 0, 0));
        assert_eq!(
            color_of("#8F00", "#FF000000"),
            Color::from_argb(0x88, 255, 0, 0)
        );
        assert_eq!(color_of(" #00FF00 ", "#FF000000"), LIME);
        assert_eq!(
            color_of("#80010203", "#FF000000"),
            Color::from_argb(0x80, 1, 2, 3)
        );
        assert_eq!(color_of("#12", "#FF0000FF"), BLUE);
        assert_eq!(hex(Color::from_argb(0x80, 1, 2, 3)), "#80010203");
    }
}
