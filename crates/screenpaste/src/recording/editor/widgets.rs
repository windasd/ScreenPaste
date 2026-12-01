//! The editor's colours (C# `Theme`, light or dark as the settings or the system say) and the
//! painting of its widgets: buttons, toggles, swatches, sliders and the export progress bar.

use screenpaste_core::color::Color;
use screenpaste_core::geom::{Point, Rect};

use super::layout::{GLYPH_FAMILY, GLYPH_FONT, Look, Widget, slider_thumb_x, ui_font};
use crate::gfx::paint::{Font, Painter, measure_text};

/// The editor's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Theme {
    pub dark: bool,
    pub window: Color,
    pub text: Color,
    pub button: Color,
    pub button_border: Color,
    pub hover: Color,
    pub press: Color,
    pub active: Color,
    pub accent: Color,
    pub control: Color,
    pub control_border: Color,
    pub track: Color,
    pub video_back: Color,
}

const fn c(a: u8, r: u8, g: u8, b: u8) -> Color {
    Color::from_argb(a, r, g, b)
}

/// The accent blue (C# `Theme.Accent`).
pub(super) const ACCENT: Color = c(0xFF, 0x3D, 0xA9, 0xFC);

impl Theme {
    /// The palette for `mode` ("Light", "Dark", anything else follows the system).
    pub fn for_mode(mode: &str) -> Theme {
        let dark = match mode.trim().to_ascii_lowercase().as_str() {
            "light" => false,
            "dark" => true,
            _ => crate::win::system_prefers_dark(),
        };
        Theme::new(dark)
    }

    pub fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                dark,
                window: c(0xFF, 0x2A, 0x2A, 0x2A),
                text: Color::WHITE,
                button: c(0x22, 0xFF, 0xFF, 0xFF),
                button_border: c(0x33, 0xFF, 0xFF, 0xFF),
                hover: c(0x1A, 0xFF, 0xFF, 0xFF),
                press: c(0x30, 0xFF, 0xFF, 0xFF),
                active: c(0x88, 0x3D, 0xA9, 0xFC),
                accent: ACCENT,
                control: c(0xFF, 0x3A, 0x3A, 0x3A),
                control_border: c(0xFF, 0x5A, 0x5A, 0x5A),
                track: c(0x30, 0xFF, 0xFF, 0xFF),
                video_back: c(0xFF, 0x11, 0x11, 0x11),
            }
        } else {
            Theme {
                dark,
                window: c(0xFF, 0xFA, 0xFA, 0xFA),
                text: c(0xFF, 0x20, 0x20, 0x20),
                button: c(0x14, 0x00, 0x00, 0x00),
                button_border: c(0x33, 0x00, 0x00, 0x00),
                hover: c(0x14, 0x00, 0x00, 0x00),
                press: c(0x22, 0x00, 0x00, 0x00),
                active: c(0x66, 0x3D, 0xA9, 0xFC),
                accent: ACCENT,
                control: Color::WHITE,
                control_border: c(0xFF, 0xAB, 0xAD, 0xB3),
                track: c(0x26, 0x00, 0x00, 0x00),
                video_back: c(0xFF, 0x11, 0x11, 0x11),
            }
        }
    }

    /// The text colour, faded (the hint line, disabled controls).
    pub fn dim_text(&self) -> Color {
        self.text.with_alpha(0x99)
    }

    fn disabled_text(&self) -> Color {
        self.text.with_alpha(0x55)
    }
}

/// How the pointer is over a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pointer {
    pub hovered: bool,
    pub pressed: bool,
}

/// Paint one widget.
pub(super) fn paint(p: &Painter, w: &Widget, theme: &Theme, s: f64, pointer: Pointer) {
    let text_color = if w.enabled {
        theme.text
    } else {
        theme.disabled_text()
    };
    match &w.look {
        Look::Glyph(glyph) => {
            button_back(p, w, theme, s, pointer);
            let font = Font {
                family: GLYPH_FAMILY,
                ..Font::ui(GLYPH_FONT * s)
            };
            p.text_centered(&glyph.to_string(), w.rect, &font, text_color);
        }
        Look::Text(label) => {
            button_back(p, w, theme, s, pointer);
            p.text_centered(label, w.rect, &ui_font(s), text_color);
        }
        Look::Style(letter) => {
            button_back(p, w, theme, s, pointer);
            style_letter(p, *letter, w.rect, s, text_color);
        }
        Look::Label(text) => {
            p.text_at(text, w.rect.top_left(), &ui_font(s), theme.text);
        }
        Look::Readout(text) => {
            let font = Font::ui(super::layout::HINT_FONT * s);
            let size = measure_text(text, &font);
            let at = Point::new(
                w.rect.right() - size.width,
                w.rect.y + (w.rect.height - size.height) / 2.0,
            );
            p.text_at(text, at, &font, theme.text);
        }
        Look::Time(text) => {
            let font = Font::ui(super::layout::TIME_FONT * s);
            let size = measure_text(text, &font);
            let at = Point::new(w.rect.x, w.rect.y + (w.rect.height - size.height) / 2.0);
            p.text_at(text, at, &font, theme.text);
        }
        Look::Swatch(color) => swatch(p, w, *color, theme, s, pointer),
        Look::Plus => {
            button_back(p, w, theme, s, pointer);
            p.text_centered("\u{FF0B}", w.rect, &Font::ui(11.0 * s), text_color);
        }
        Look::Slider { value, min, max } => slider(p, w.rect, *value, *min, *max, theme, s),
        Look::FontCombo => {}
        Look::Progress(value) => {
            let r = w.rect;
            let radius = r.height / 2.0;
            p.fill_rounded(r, radius, theme.track);
            let filled = Rect::new(r.x, r.y, r.width * value.clamp(0.0, 1.0), r.height);
            if filled.width > 0.5 {
                p.fill_rounded(filled, radius, theme.accent);
            }
        }
    }
}

/// A button's background: chosen, pressed or hovered tint over the plain one, and a border
/// (the accent for the default button).
fn button_back(p: &Painter, w: &Widget, theme: &Theme, s: f64, pointer: Pointer) {
    let radius = 3.0 * s;
    let r = w.rect;
    p.fill_rounded(r, radius, theme.button);
    if w.active {
        p.fill_rounded(r, radius, theme.active);
    }
    if w.enabled && pointer.pressed {
        p.fill_rounded(r, radius, theme.press);
    } else if w.enabled && pointer.hovered {
        p.fill_rounded(r, radius, theme.hover);
    }
    let border = if w.emphasis {
        theme.accent
    } else {
        theme.button_border
    };
    p.stroke_rounded(r.inflate(-0.5, -0.5), radius, border, 1.0);
}

/// The B / I / S toggles show their letter in the style they switch.
fn style_letter(p: &Painter, letter: char, rect: Rect, s: f64, color: Color) {
    let mut font = ui_font(s);
    match letter {
        'B' => font.bold = true,
        'I' => font.italic = true,
        _ => {}
    }
    let text = letter.to_string();
    p.text_centered(&text, rect, &font, color);
    if letter == 'S' {
        let size = measure_text(&text, &font);
        let y = rect.center().y + 0.5;
        let half = size.width / 2.0 + 1.0 * s;
        p.line(
            Point::new(rect.center().x - half, y),
            Point::new(rect.center().x + half, y),
            color,
            1.0,
        );
    }
}

/// A swatch: the colour (over a checkerboard when translucent), outlined in the accent when
/// it is the tool's colour.
fn swatch(p: &Painter, w: &Widget, color: Color, theme: &Theme, s: f64, pointer: Pointer) {
    let r = w.rect;
    if color.a < 0xFF {
        p.fill_rect(r, Color::WHITE);
        let cell = (4.0 * s).max(2.0);
        let mut y = r.y;
        let mut row = 0;
        while y < r.bottom() {
            let mut x = r.x + if row % 2 == 0 { 0.0 } else { cell };
            while x < r.right() {
                let tile = Rect::new(x, y, cell.min(r.right() - x), cell.min(r.bottom() - y));
                p.fill_rect(tile, c(0xFF, 0xC8, 0xC8, 0xC8));
                x += 2.0 * cell;
            }
            y += cell;
            row += 1;
        }
    }
    p.fill_rect(r, color);
    let (border, width) = if w.active {
        (theme.accent, 2.0)
    } else if pointer.hovered {
        (theme.text, 1.0)
    } else {
        (c(0x88, 0xFF, 0xFF, 0xFF), 1.0)
    };
    let inset = width / 2.0;
    p.stroke_rect(r.inflate(-inset, -inset), border, width * s.clamp(1.0, 1.5));
}

/// A slider: the track, the part up to the value in the accent, and a round thumb.
fn slider(p: &Painter, r: Rect, value: f64, min: f64, max: f64, theme: &Theme, s: f64) {
    let track_h = 4.0 * s;
    let cy = r.center().y;
    let thumb_x = slider_thumb_x(r, value, min, max);
    let inset = r.height / 2.0;
    let track = Rect::new(
        r.x + inset,
        cy - track_h / 2.0,
        r.width - 2.0 * inset,
        track_h,
    );
    p.fill_rounded(track, track_h / 2.0, theme.track);
    let done = Rect::new(track.x, track.y, (thumb_x - track.x).max(0.0), track_h);
    p.fill_rounded(done, track_h / 2.0, theme.accent);
    let radius = 6.0 * s;
    let thumb = Rect::new(thumb_x - radius, cy - radius, 2.0 * radius, 2.0 * radius);
    p.fill_ellipse(thumb, theme.accent);
    p.stroke_ellipse(thumb.inflate(-0.5, -0.5), theme.window, 1.0);
}
