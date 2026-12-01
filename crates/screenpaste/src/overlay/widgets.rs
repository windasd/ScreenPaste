//! The toolbar's controls, drawn with Direct2D (C# WPF buttons, toggles, sliders, swatches and
//! the font combo of `BuildToolbar`): what each one is, how big it is, how it draws, and what a
//! click on it does ([`ToolbarAction`]).

use screenpaste_core::color::Color;
use screenpaste_core::editor::tool_kind::{BlurKind, ShapeKind, ToolKind};
use screenpaste_core::geom::{Point, Rect};

use crate::app;
use crate::gfx::paint::{Font, Painter, measure_text};

pub(super) const ICON_FONT: &str = "Segoe MDL2 Assets";
pub(super) const ACCENT: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);

/// What a toolbar control does.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ToolbarAction {
    Tool(ToolKind),
    Undo,
    Redo,
    Copy,
    Save,
    Pin,
    Close,
    Color(Color),
    MoreColors,
    RemoveCustomColor(Color),
    /// The wheel on a swatch: the colour's opacity one step.
    OpacityStep(i32),
    Slider(SliderId, f64),
    ShapeKind(ShapeKind),
    ShapeFilled(bool),
    ArrowStart,
    ArrowEnd,
    BlurKind(BlurKind),
    Bold,
    Italic,
    Strikethrough,
    Font(String),
    MagnifyShape(ShapeKind),
    MagnifyConnector,
    MagnifyShadow,
    MagnifySmooth,
    MagnifyAnnotations,
    NumberStep(i32),
    ChooseSticker,
}

/// Which slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SliderId {
    /// The editing tool's width-like value (pen width, font size, strength, border ...).
    Width,
    /// The pen's opacity.
    Opacity,
    /// The magnifier's zoom.
    Zoom,
}

/// What a button shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Look {
    /// A Segoe MDL2 Assets glyph.
    Glyph(char),
    /// A glyph from another font (the number tool's ①).
    Symbol(char, &'static str),
    Text(String),
    Bold,
    Italic,
    Strike,
}

/// One control of the toolbar.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Widget {
    Button {
        action: ToolbarAction,
        look: Look,
        active: bool,
        enabled: bool,
        tip: String,
    },
    Separator,
    Label(String),
    /// A slider with its readout.
    Slider {
        id: SliderId,
        min: f64,
        max: f64,
        value: f64,
        readout: String,
        track: f64,
    },
    Swatch {
        color: Color,
        custom: bool,
        selected: bool,
    },
    /// The text tool's font, opening the font list.
    Font(String),
}

/// The toolbar's colours, dark or light as the app's theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Theme {
    pub panel: Color,
    pub border: Color,
    pub fg: Color,
    pub button_bg: Color,
    pub button_border: Color,
    pub separator: Color,
    pub active: Color,
    pub hover: Color,
}

impl Theme {
    /// The theme the settings choose (System follows Windows' apps theme).
    pub fn current() -> Theme {
        let dark = match app::settings().theme.trim().to_ascii_lowercase().as_str() {
            "light" => false,
            "dark" => true,
            _ => crate::win::system_prefers_dark(),
        };
        if dark {
            Theme {
                panel: Color::from_argb(0xF2, 0x22, 0x22, 0x22),
                border: Color::from_argb(0x55, 0xFF, 0xFF, 0xFF),
                fg: Color::WHITE,
                button_bg: Color::from_argb(0x22, 0xFF, 0xFF, 0xFF),
                button_border: Color::from_argb(0x33, 0xFF, 0xFF, 0xFF),
                separator: Color::from_argb(0x44, 0xFF, 0xFF, 0xFF),
                active: Color::from_argb(0x88, 0x3D, 0xA9, 0xFC),
                hover: Color::from_argb(0x44, 0xFF, 0xFF, 0xFF),
            }
        } else {
            Theme {
                panel: Color::from_argb(0xF7, 0xFA, 0xFA, 0xFA),
                border: Color::from_argb(0x55, 0x00, 0x00, 0x00),
                fg: Color::from_rgb(0x20, 0x20, 0x20),
                button_bg: Color::from_argb(0x14, 0x00, 0x00, 0x00),
                button_border: Color::from_argb(0x33, 0x00, 0x00, 0x00),
                separator: Color::from_argb(0x33, 0x00, 0x00, 0x00),
                active: Color::from_argb(0x66, 0x3D, 0xA9, 0xFC),
                hover: Color::from_argb(0x2A, 0x00, 0x00, 0x00),
            }
        }
    }
}

fn ui(size: f64) -> Font<'static> {
    Font::ui(size)
}

/// Readout width of a slider (C# `MinWidth = 26`).
const READOUT: f64 = 28.0;

impl Widget {
    /// The control's size at 100% (the toolbar scales it).
    pub fn size(&self) -> (f64, f64) {
        match self {
            Widget::Button { look, .. } => match look {
                Look::Glyph(_) | Look::Symbol(..) => (36.0, 28.0),
                Look::Bold | Look::Italic | Look::Strike => (28.0, 24.0),
                Look::Text(t) => (measure_text(t, &ui(12.0)).width + 20.0, 24.0),
            },
            Widget::Separator => (9.0, 24.0),
            Widget::Label(t) => (measure_text(t, &ui(12.0)).width + 12.0, 24.0),
            Widget::Slider { track, .. } => (track + 2.0 + READOUT, 24.0),
            Widget::Swatch { .. } => (20.0, 24.0),
            Widget::Font(_) => (154.0, 24.0),
        }
    }

    /// Whether a press on it does something (the hand cursor; the rest drags the toolbar).
    pub fn is_control(&self) -> bool {
        matches!(
            self,
            Widget::Button { enabled: true, .. }
                | Widget::Slider { .. }
                | Widget::Swatch { .. }
                | Widget::Font(_)
        )
    }

    /// The tooltip, if any.
    pub fn tip(&self) -> Option<&str> {
        match self {
            Widget::Button { tip, .. } if !tip.is_empty() => Some(tip),
            _ => None,
        }
    }

    /// The slider track inside the control's rect `r`.
    pub fn track_rect(&self, r: Rect, s: f64) -> Option<Rect> {
        match self {
            Widget::Slider { track, .. } => {
                Some(Rect::new(r.x + 6.0 * s, r.y, (track - 12.0) * s, r.height))
            }
            _ => None,
        }
    }

    /// The slider value at `x` in `r`.
    pub fn slider_value(&self, r: Rect, s: f64, x: f64) -> Option<f64> {
        let Widget::Slider { min, max, .. } = self else {
            return None;
        };
        let t = self.track_rect(r, s)?;
        let f = ((x - t.x) / t.width.max(1.0)).clamp(0.0, 1.0);
        Some(min + f * (max - min))
    }

    pub fn draw(&self, p: &Painter, r: Rect, s: f64, theme: &Theme, hovered: bool) {
        match self {
            Widget::Button {
                look,
                active,
                enabled,
                ..
            } => draw_button(p, r, s, theme, look, *active, *enabled, hovered),
            Widget::Separator => p.fill_rect(
                Rect::new(r.center().x.round(), r.y + 2.0 * s, 1.0, r.height - 4.0 * s),
                theme.separator,
            ),
            Widget::Label(t) => {
                let text = Rect::new(r.x + 8.0 * s, r.y, r.width - 12.0 * s, r.height);
                draw_text_left(p, t, text, &ui(12.0 * s), theme.fg);
            }
            Widget::Slider {
                min,
                max,
                value,
                readout,
                ..
            } => {
                let Some(t) = self.track_rect(r, s) else {
                    return;
                };
                let y = t.center().y;
                let f = ((value - min) / (max - min).max(f64::EPSILON)).clamp(0.0, 1.0);
                let x = t.x + f * t.width;
                p.fill_rounded(
                    Rect::new(t.x, y - 2.0 * s, t.width, 4.0 * s),
                    2.0 * s,
                    theme.button_border,
                );
                p.fill_rounded(
                    Rect::new(t.x, y - 2.0 * s, x - t.x, 4.0 * s),
                    2.0 * s,
                    ACCENT,
                );
                let thumb = Rect::new(x - 5.0 * s, y - 8.0 * s, 10.0 * s, 16.0 * s);
                p.fill_rounded(thumb, 3.0 * s, if hovered { ACCENT } else { theme.fg });
                let text = Rect::new(t.right() + 6.0 * s, r.y, READOUT * s, r.height);
                p.text_centered(readout, text, &ui(11.0 * s), theme.fg);
            }
            Widget::Swatch {
                color, selected, ..
            } => {
                let sw = Rect::new(
                    r.center().x - 8.0 * s,
                    r.center().y - 8.0 * s,
                    16.0 * s,
                    16.0 * s,
                );
                if color.a < 255 {
                    checkerboard(p, sw, s);
                }
                p.fill_rect(sw, *color);
                let (ring, width) = if *selected {
                    (ACCENT, 2.0)
                } else if hovered {
                    (theme.fg, 1.0)
                } else {
                    (Color::from_argb(0x88, 0xFF, 0xFF, 0xFF), 1.0)
                };
                p.stroke_rect(sw.inflate(-width / 2.0, -width / 2.0), ring, width);
            }
            Widget::Font(name) => {
                let b = r.inflate(-2.0 * s, -s);
                p.fill_rect(b, theme.button_bg);
                p.stroke_rect(
                    b.inflate(-0.5, -0.5),
                    if hovered { ACCENT } else { theme.button_border },
                    1.0,
                );
                let text = Rect::new(b.x + 6.0 * s, b.y, b.width - 24.0 * s, b.height);
                p.push_clip(text);
                draw_text_left(p, name, text, &ui(12.0 * s), theme.fg);
                p.pop_clip();
                let arrow = Rect::new(b.right() - 20.0 * s, b.y, 18.0 * s, b.height);
                let glyph = Font {
                    family: ICON_FONT,
                    size: 9.0 * s,
                    bold: false,
                    italic: false,
                    strikethrough: false,
                };
                p.text_centered("\u{E70D}", arrow, &glyph, theme.fg);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_button(
    p: &Painter,
    r: Rect,
    s: f64,
    theme: &Theme,
    look: &Look,
    active: bool,
    enabled: bool,
    hovered: bool,
) {
    let b = r.inflate(-2.0 * s, 0.0);
    let back = if active {
        theme.active
    } else if hovered && enabled {
        theme.hover
    } else {
        theme.button_bg
    };
    p.fill_rounded(b, 3.0 * s, back);
    p.stroke_rounded(b.inflate(-0.5, -0.5), 3.0 * s, theme.button_border, 1.0);
    let fg = if enabled {
        theme.fg
    } else {
        theme.fg.with_alpha(0x60)
    };
    match look {
        Look::Glyph(c) => {
            let f = Font {
                family: ICON_FONT,
                size: 16.0 * s,
                bold: false,
                italic: false,
                strikethrough: false,
            };
            p.text_centered(&c.to_string(), b, &f, fg);
        }
        Look::Symbol(c, family) => {
            let f = Font {
                family,
                size: 18.0 * s,
                bold: false,
                italic: false,
                strikethrough: false,
            };
            p.text_centered(&c.to_string(), b, &f, fg);
        }
        Look::Text(t) => p.text_centered(t, b, &ui(12.0 * s), fg),
        Look::Bold => p.text_centered("B", b, &ui(13.0 * s).bold(), fg),
        Look::Italic => {
            let f = Font {
                italic: true,
                ..ui(13.0 * s)
            };
            p.text_centered("I", b, &f, fg);
        }
        Look::Strike => {
            p.text_centered("S", b, &ui(13.0 * s), fg);
            let c = b.center();
            p.fill_rect(
                Rect::new(c.x - 5.0 * s, c.y, 10.0 * s, 1.0 * s.max(1.0)),
                fg,
            );
        }
    }
}

/// Text vertically centred, left-aligned in `r`.
pub(super) fn draw_text_left(p: &Painter, text: &str, r: Rect, font: &Font<'_>, c: Color) {
    let h = measure_text(text, font).height;
    p.text_at(text, Point::new(r.x, r.y + (r.height - h) / 2.0), font, c);
}

/// The checkerboard behind a translucent swatch (C# `Theme.SwatchBrush`).
fn checkerboard(p: &Painter, r: Rect, s: f64) {
    let cell = (4.0 * s).round().max(2.0);
    p.fill_rect(r, Color::WHITE);
    let (cols, rows) = (
        (r.width / cell).ceil() as i32,
        (r.height / cell).ceil() as i32,
    );
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 == 1 {
                let c = Rect::new(
                    r.x + f64::from(col) * cell,
                    r.y + f64::from(row) * cell,
                    cell,
                    cell,
                )
                .intersect(&r);
                p.fill_rect(c, Color::from_rgb(0xCC, 0xCC, 0xCC));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slider(min: f64, max: f64) -> Widget {
        Widget::Slider {
            id: SliderId::Width,
            min,
            max,
            value: min,
            readout: String::new(),
            track: 100.0,
        }
    }

    #[test]
    fn a_slider_maps_its_track_to_its_range() {
        let w = slider(0.0, 10.0);
        let r = Rect::new(0.0, 0.0, 130.0, 24.0);
        let t = w.track_rect(r, 1.0).map(|t| (t.x, t.right()));
        assert_eq!(t, Some((6.0, 94.0)));
        assert_eq!(w.slider_value(r, 1.0, 6.0), Some(0.0));
        assert_eq!(w.slider_value(r, 1.0, 94.0), Some(10.0));
        assert_eq!(w.slider_value(r, 1.0, 50.0), Some(5.0));
        assert_eq!(w.slider_value(r, 1.0, 500.0), Some(10.0));
    }

    #[test]
    fn only_working_controls_take_presses() {
        assert!(slider(0.0, 1.0).is_control());
        assert!(!Widget::Separator.is_control());
        assert!(!Widget::Label("x".into()).is_control());
        let disabled = Widget::Button {
            action: ToolbarAction::Undo,
            look: Look::Glyph('a'),
            active: false,
            enabled: false,
            tip: String::new(),
        };
        assert!(!disabled.is_control());
    }
}
