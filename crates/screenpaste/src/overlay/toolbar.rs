//! The capture toolbar (C# `BuildToolbar`): the tools, undo/redo and the outputs in one row
//! under the region, and an options row for the current tool (its colour swatches). Drawn
//! with Direct2D; the icons are Segoe MDL2 Assets glyphs, as in the C# app.

use screenpaste_core::color::Color;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect};

use crate::gfx::paint::{Font, Painter};

const BACK: Color = Color::from_argb(0xF2, 0x22, 0x22, 0x22);
const HOVER: Color = Color::from_argb(0x33, 0xFF, 0xFF, 0xFF);
const CHOSEN: Color = Color::from_argb(0x66, 0x3D, 0xA9, 0xFC);
const ICON: Color = Color::WHITE;
const DISABLED: Color = Color::from_argb(0x60, 0xFF, 0xFF, 0xFF);
const SEPARATOR: Color = Color::from_argb(0x40, 0xFF, 0xFF, 0xFF);
const ICON_FONT: &str = "Segoe MDL2 Assets";

/// The swatches of the options row (C# palette order).
pub(super) const PALETTE: [Color; 8] = [
    Color::from_rgb(0xFF, 0x3B, 0x30),
    Color::from_rgb(0xFF, 0x95, 0x00),
    Color::from_rgb(0xFF, 0xEB, 0x3B),
    Color::from_rgb(0x34, 0xC7, 0x59),
    Color::from_rgb(0x00, 0x7A, 0xFF),
    Color::from_rgb(0xAF, 0x52, 0xDE),
    Color::from_rgb(0x00, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xFF, 0xFF),
];

/// What a toolbar click does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ToolbarAction {
    Tool(ToolKind),
    Undo,
    Redo,
    Copy,
    Save,
    Pin,
    Close,
    Color(Color),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Button { action: ToolbarAction, glyph: char },
    Separator,
    Swatch(Color),
}

/// The tools row, in the C# order.
const ROW: [Item; 18] = [
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::MarkerPen),
        glyph: '\u{E70F}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Highlighter),
        glyph: '\u{E891}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Text),
        glyph: '\u{E8D2}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Shape),
        glyph: '\u{E71A}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Line),
        glyph: '\u{E72A}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Sticker),
        glyph: '\u{E8B9}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Blur),
        glyph: '\u{E80A}',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Magnify),
        glyph: '\u{E71E}',
    },
    // The number tool shows the next number instead of a glyph (drawn specially).
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Number),
        glyph: '#',
    },
    Item::Button {
        action: ToolbarAction::Tool(ToolKind::Eraser),
        glyph: '\u{E75C}',
    },
    Item::Separator,
    Item::Button {
        action: ToolbarAction::Undo,
        glyph: '\u{E7A7}',
    },
    Item::Button {
        action: ToolbarAction::Redo,
        glyph: '\u{E7A6}',
    },
    Item::Separator,
    Item::Button {
        action: ToolbarAction::Copy,
        glyph: '\u{E8C8}',
    },
    Item::Button {
        action: ToolbarAction::Save,
        glyph: '\u{E74E}',
    },
    Item::Button {
        action: ToolbarAction::Pin,
        glyph: '\u{E840}',
    },
    Item::Button {
        action: ToolbarAction::Close,
        glyph: '\u{E711}',
    },
];

/// What the toolbar shows besides its layout.
pub(super) struct ToolbarState {
    pub tool: ToolKind,
    pub can_undo: bool,
    pub can_redo: bool,
    pub color: Option<Color>,
    pub next_number: i32,
}

/// The laid-out toolbar.
pub(super) struct Toolbar {
    bounds: Rect,
    items: Vec<(Rect, Item)>,
    scale: f64,
    pub hover: Option<usize>,
}

impl Toolbar {
    /// Lay the toolbar out under `region` (right-aligned), above it when there is no room
    /// below, inside it as a last resort; always within `monitor` (overlay-local).
    pub fn layout(region: Rect, monitor: Rect, scale: f64, color: Option<Color>) -> Toolbar {
        let button = (32.0 * scale).round();
        let pad = (6.0 * scale).round();
        let sep = (9.0 * scale).round();
        let gap = (6.0 * scale).round();

        let row_width: f64 = ROW
            .iter()
            .map(|i| {
                if matches!(i, Item::Separator) {
                    sep
                } else {
                    button
                }
            })
            .sum::<f64>()
            + 2.0 * pad;
        let swatch = (22.0 * scale).round();
        let options_width = PALETTE.len() as f64 * (swatch + pad) + pad;
        let has_options = color.is_some();
        let width = row_width.max(if has_options { options_width } else { 0.0 });
        let height = button + 2.0 * pad + if has_options { swatch + pad } else { 0.0 };

        let x = (region.right() - width).clamp(
            monitor.left(),
            (monitor.right() - width).max(monitor.left()),
        );
        let below = region.bottom() + gap;
        let above = region.top() - gap - height;
        let y = if below + height <= monitor.bottom() {
            below
        } else if above >= monitor.top() {
            above
        } else {
            (region.bottom() - height - gap).max(monitor.top())
        };

        let bounds = Rect::new(x, y, width, height);
        let mut items = Vec::new();
        let mut cx = x + pad;
        for item in ROW {
            let w = if matches!(item, Item::Separator) {
                sep
            } else {
                button
            };
            items.push((Rect::new(cx, y + pad, w, button), item));
            cx += w;
        }
        if has_options {
            let mut sx = x + pad;
            let sy = y + pad + button + pad / 2.0;
            for c in PALETTE {
                items.push((Rect::new(sx, sy, swatch, swatch), Item::Swatch(c)));
                sx += swatch + pad;
            }
        }
        Toolbar {
            bounds,
            items,
            scale,
            hover: None,
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        self.bounds.contains(p)
    }

    fn index_at(&self, p: Point) -> Option<usize> {
        self.items
            .iter()
            .position(|(r, item)| !matches!(item, Item::Separator) && r.contains(p))
    }

    /// Track the hovered item; true when it changed (repaint).
    pub fn set_hover(&mut self, p: Point) -> bool {
        let hover = self.index_at(p);
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    pub fn hit(&self, p: Point) -> Option<ToolbarAction> {
        match self.items.get(self.index_at(p)?)?.1 {
            Item::Button { action, .. } => Some(action),
            Item::Swatch(c) => Some(ToolbarAction::Color(c)),
            Item::Separator => None,
        }
    }

    pub fn draw(&self, p: &Painter, state: &ToolbarState) {
        p.fill_rounded(self.bounds, 6.0 * self.scale, BACK);
        let icon_font = Font {
            family: ICON_FONT,
            size: 16.0 * self.scale,
            bold: false,
            italic: false,
            strikethrough: false,
        };
        let number_font = Font::ui(14.0 * self.scale).bold();
        for (i, (r, item)) in self.items.iter().enumerate() {
            let hovered = self.hover == Some(i);
            match *item {
                Item::Separator => {
                    let x = r.center().x.round() + 0.5;
                    p.fill_rect(
                        Rect::new(x, r.top() + r.height * 0.2, 1.0, r.height * 0.6),
                        SEPARATOR,
                    );
                }
                Item::Button { action, glyph } => {
                    let chosen = matches!(action, ToolbarAction::Tool(t) if t == state.tool);
                    let enabled = match action {
                        ToolbarAction::Undo => state.can_undo,
                        ToolbarAction::Redo => state.can_redo,
                        _ => true,
                    };
                    if chosen {
                        p.fill_rounded(*r, 4.0 * self.scale, CHOSEN);
                    } else if hovered && enabled {
                        p.fill_rounded(*r, 4.0 * self.scale, HOVER);
                    }
                    let color = if enabled { ICON } else { DISABLED };
                    if action == ToolbarAction::Tool(ToolKind::Number) {
                        p.text_centered(&state.next_number.to_string(), *r, &number_font, color);
                    } else {
                        p.text_centered(&glyph.to_string(), *r, &icon_font, color);
                    }
                }
                Item::Swatch(c) => {
                    p.fill_rounded(*r, 3.0 * self.scale, c);
                    let ring = if state.color.map(|s| s.with_alpha(255)) == Some(c) {
                        Color::from_rgb(0x3D, 0xA9, 0xFC)
                    } else if hovered {
                        Color::WHITE
                    } else {
                        Color::from_argb(0x66, 0xFF, 0xFF, 0xFF)
                    };
                    p.stroke_rounded(
                        r.inflate(1.5, 1.5),
                        4.0 * self.scale,
                        ring,
                        if ring.a == 0xFF { 2.0 } else { 1.0 },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn sits_under_the_region_right_aligned() {
        let region = Rect::new(800.0, 100.0, 900.0, 400.0);
        let t = Toolbar::layout(region, MONITOR, 1.0, None);
        assert_eq!(t.bounds.right(), region.right());
        assert!(t.bounds.top() > region.bottom());
    }

    #[test]
    fn goes_above_when_there_is_no_room_below() {
        let region = Rect::new(100.0, 600.0, 900.0, 470.0);
        let t = Toolbar::layout(region, MONITOR, 1.0, Some(PALETTE[0]));
        assert!(t.bounds.bottom() < region.top());
    }

    #[test]
    fn stays_on_the_monitor() {
        let region = Rect::new(0.0, 0.0, 100.0, 1080.0);
        let t = Toolbar::layout(region, MONITOR, 1.0, None);
        assert!(t.bounds.left() >= 0.0 && t.bounds.right() <= MONITOR.right());
        assert!(t.bounds.bottom() <= MONITOR.bottom());
    }

    #[test]
    fn hits_buttons_and_swatches() {
        let region = Rect::new(800.0, 100.0, 900.0, 400.0);
        let t = Toolbar::layout(region, MONITOR, 1.0, Some(PALETTE[0]));
        let first = t.items[0].0.center();
        assert_eq!(t.hit(first), Some(ToolbarAction::Tool(ToolKind::MarkerPen)));
        let swatch = t
            .items
            .iter()
            .find(|(_, i)| matches!(i, Item::Swatch(_)))
            .map(|(r, _)| r.center());
        assert_eq!(
            swatch.and_then(|s| t.hit(s)),
            Some(ToolbarAction::Color(PALETTE[0]))
        );
        assert_eq!(t.hit(Point::new(0.0, 0.0)), None);
    }
}
