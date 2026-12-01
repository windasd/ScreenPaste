//! The capture toolbar (C# `BuildToolbar`, `PositionToolbar`, the toolbar drag): the tools,
//! undo/redo and the outputs in one row, and the options of the editing tool in a second
//! (options.rs builds the rows). It sits under the region, right-aligned, above it when there
//! is no room below, inside it as a last resort, and can be dragged by its empty chrome. The
//! font list of the text options opens below it; hovering a button shows its tooltip with the
//! key.

use std::cell::RefCell;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{Point, Rect, Vector};
use screenpaste_core::input::key::Key;

use super::widgets::{Theme, ToolbarAction, Widget, draw_text_left};
use crate::gfx::paint::{Font, Painter, measure_text, system_font_families};

/// Rows of the font list shown at once.
const FONT_ROWS: usize = 12;
const FONT_ROW_H: f64 = 22.0;
const FONT_LIST_W: f64 = 220.0;

thread_local! {
    /// The installed fonts, read once.
    static FONTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

fn fonts() -> Vec<String> {
    FONTS.with(|f| {
        f.borrow_mut()
            .get_or_insert_with(system_font_families)
            .clone()
    })
}

/// The open font list.
struct FontList {
    rect: Rect,
    fonts: Vec<String>,
    first: usize,
    current: Option<usize>,
    hover: Option<usize>,
}

impl FontList {
    fn row_rect(&self, i: usize, s: f64) -> Rect {
        Rect::new(
            self.rect.x,
            self.rect.y + (i - self.first) as f64 * FONT_ROW_H * s,
            self.rect.width,
            FONT_ROW_H * s,
        )
    }

    fn index_at(&self, p: Point, s: f64) -> Option<usize> {
        if !self.rect.contains(p) {
            return None;
        }
        let i = self.first + ((p.y - self.rect.y) / (FONT_ROW_H * s)) as usize;
        (i < self.fonts.len()).then_some(i)
    }

    fn scroll(&mut self, rows: i32) {
        let max = self.fonts.len().saturating_sub(FONT_ROWS);
        self.first = (self.first as i64 + i64::from(rows)).clamp(0, max as i64) as usize;
    }

    fn reveal(&mut self, i: usize) {
        if i < self.first {
            self.first = i;
        } else if i >= self.first + FONT_ROWS {
            self.first = i + 1 - FONT_ROWS;
        }
    }
}

/// The laid-out toolbar and what the pointer is doing with it.
pub(super) struct Toolbar {
    bounds: Rect,
    /// The monitor it is on (overlay-local), for the tooltip.
    monitor: Rect,
    items: Vec<(Rect, Widget)>,
    scale: f64,
    theme: Theme,
    hover: Option<usize>,
    tooltip: bool,
    /// The slider being dragged (its item index).
    slider: Option<usize>,
    /// The grab offset while the toolbar is dragged by its chrome.
    moving: Option<Vector>,
    /// Where the user dragged it, kept until the region changes.
    placed: Option<Point>,
    fonts: Option<FontList>,
}

impl Toolbar {
    pub fn new() -> Toolbar {
        Toolbar {
            bounds: Rect::EMPTY,
            monitor: Rect::EMPTY,
            items: Vec::new(),
            scale: 1.0,
            theme: Theme::current(),
            hover: None,
            tooltip: false,
            slider: None,
            moving: None,
            placed: None,
            fonts: None,
        }
    }

    /// Lay `rows` out: under `region` (right-aligned), above it when there is no room below,
    /// inside it as a last resort, always within `monitor` (overlay-local); or where the user
    /// dragged it.
    pub fn layout(&mut self, rows: &[Vec<Widget>], region: Rect, monitor: Rect, scale: f64) {
        let s = scale;
        let pad = (6.0 * s).round();
        let row_gap = (6.0 * s).round();
        let sizes: Vec<Vec<(f64, f64)>> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|w| {
                        let (a, b) = w.size();
                        ((a * s).round(), (b * s).round())
                    })
                    .collect()
            })
            .collect();
        let row_w: Vec<f64> = sizes
            .iter()
            .map(|r| r.iter().map(|(w, _)| w).sum())
            .collect();
        let row_h: Vec<f64> = sizes
            .iter()
            .map(|r| r.iter().map(|(_, h)| *h).fold(0.0, f64::max))
            .collect();
        let width = row_w.iter().copied().fold(0.0, f64::max) + 2.0 * pad;
        let height =
            row_h.iter().sum::<f64>() + row_gap * (rows.len().saturating_sub(1)) as f64 + 2.0 * pad;

        let origin = match self.placed {
            Some(at) => clamp_into(at, width, height, monitor),
            None => default_place(region, monitor, width, height, s),
        };
        self.bounds = Rect::new(origin.x, origin.y, width, height);
        self.items.clear();
        let mut y = origin.y + pad;
        for ((row, size), h) in rows.iter().zip(&sizes).zip(&row_h) {
            let mut x = origin.x + pad;
            for (w, (cw, ch)) in row.iter().zip(size) {
                self.items
                    .push((Rect::new(x, y + (h - ch) / 2.0, *cw, *ch), w.clone()));
                x += cw;
            }
            y += h + row_gap;
        }
        self.scale = s;
        self.monitor = monitor;
        self.theme = Theme::current();
        if self.hover.is_some_and(|i| i >= self.items.len()) {
            self.hover = None;
        }
        if self.slider.is_some_and(|i| i >= self.items.len()) {
            self.slider = None;
        }
    }

    /// Forget where the user dragged it (the region changed).
    pub fn reset_place(&mut self) {
        self.placed = None;
    }

    pub fn contains(&self, p: Point) -> bool {
        self.bounds.contains(p) || self.fonts.as_ref().is_some_and(|f| f.rect.contains(p))
    }

    fn index_at(&self, p: Point) -> Option<usize> {
        self.items.iter().position(|(r, _)| r.contains(p))
    }

    /// Whether the pointer is over a working control (a hand cursor) rather than chrome.
    pub fn over_control(&self, p: Point) -> bool {
        self.fonts.as_ref().is_some_and(|f| f.rect.contains(p))
            || self
                .index_at(p)
                .is_some_and(|i| self.items[i].1.is_control())
    }

    /// Track the hovered control; true when it changed (the tooltip waits again).
    pub fn set_hover(&mut self, p: Point) -> bool {
        if let Some(f) = &mut self.fonts {
            f.hover = f.index_at(p, self.scale);
        }
        let hover = self.index_at(p).filter(|&i| self.items[i].1.is_control());
        let changed = hover != self.hover;
        if changed {
            self.hover = hover;
            self.tooltip = false;
        }
        changed && hover.is_some()
    }

    /// The hover lasted: show its tooltip.
    pub fn show_tooltip(&mut self) {
        self.tooltip = self.hover.is_some();
    }

    /// A press at `p`: what it does, if anything. A press on the chrome starts dragging the
    /// toolbar, on a slider dragging its thumb.
    pub fn press(&mut self, p: Point) -> Option<ToolbarAction> {
        self.tooltip = false;
        if let Some(f) = &self.fonts {
            let picked = f.index_at(p, self.scale).map(|i| f.fonts[i].clone());
            self.fonts = None;
            return picked.map(ToolbarAction::Font);
        }
        let Some(i) = self.index_at(p) else {
            self.moving = Some(self.bounds.top_left() - p);
            return None;
        };
        let (r, w) = &self.items[i];
        match w {
            Widget::Button {
                action,
                enabled: true,
                ..
            } => Some(action.clone()),
            Widget::Swatch { color, .. } => Some(ToolbarAction::Color(*color)),
            Widget::Slider { id, .. } => {
                let value = w.slider_value(*r, self.scale, p.x)?;
                self.slider = Some(i);
                Some(ToolbarAction::Slider(*id, value))
            }
            Widget::Font(name) => {
                let (r, name) = (*r, name.clone());
                self.open_fonts(r, &name);
                None
            }
            _ => {
                self.moving = Some(self.bounds.top_left() - p);
                None
            }
        }
    }

    fn open_fonts(&mut self, anchor: Rect, current: &str) {
        let s = self.scale;
        let fonts = fonts();
        let rows = fonts.len().min(FONT_ROWS) as f64;
        let current = fonts.iter().position(|f| f.eq_ignore_ascii_case(current));
        let height = rows * FONT_ROW_H * s;
        let below = Rect::new(anchor.x, anchor.bottom() + 2.0, FONT_LIST_W * s, height);
        let rect = if below.bottom() > self.bounds.bottom() + height && anchor.y - height > 0.0 {
            Rect::new(anchor.x, anchor.y - height - 2.0, FONT_LIST_W * s, height)
        } else {
            below
        };
        let mut list = FontList {
            rect,
            fonts,
            first: 0,
            current,
            hover: None,
        };
        if let Some(c) = current {
            list.reveal(c);
        }
        self.fonts = Some(list);
    }

    pub fn drop_down_open(&self) -> bool {
        self.fonts.is_some()
    }

    pub fn close_drop_down(&mut self) {
        self.fonts = None;
    }

    /// A key while the font list is open: the arrows move through it, Enter takes the font,
    /// Esc closes it.
    pub fn drop_down_key(&mut self, key: Key) -> Option<ToolbarAction> {
        let list = self.fonts.as_mut()?;
        let last = list.fonts.len().saturating_sub(1);
        let current = list.current.unwrap_or(0);
        match key {
            Key::Escape => self.fonts = None,
            Key::Return => {
                let font = list.current.and_then(|i| list.fonts.get(i).cloned());
                self.fonts = None;
                return font.map(ToolbarAction::Font);
            }
            Key::Up => list.current = Some(current.saturating_sub(1)),
            Key::Down => list.current = Some((current + 1).min(last)),
            Key::PageUp => list.current = Some(current.saturating_sub(FONT_ROWS)),
            Key::PageDown => list.current = Some((current + FONT_ROWS).min(last)),
            _ => return None,
        }
        if let Some(list) = &mut self.fonts {
            if let Some(c) = list.current {
                list.reveal(c);
            }
        }
        None
    }

    /// A right-click: a custom swatch removes its colour.
    pub fn right_click(&self, p: Point) -> Option<ToolbarAction> {
        match &self.items[self.index_at(p)?].1 {
            Widget::Swatch {
                color,
                custom: true,
                ..
            } => Some(ToolbarAction::RemoveCustomColor(*color)),
            _ => None,
        }
    }

    /// The wheel: the font list scrolls; a swatch (or the "+") steps the colour's opacity.
    pub fn wheel(&mut self, p: Point, direction: i32) -> Option<ToolbarAction> {
        if let Some(f) = &mut self.fonts {
            if f.rect.contains(p) {
                f.scroll(-3 * direction);
                return None;
            }
        }
        match &self.items[self.index_at(p)?].1 {
            Widget::Swatch { .. }
            | Widget::Button {
                action: ToolbarAction::MoreColors,
                ..
            } => Some(ToolbarAction::OpacityStep(direction)),
            _ => None,
        }
    }

    pub fn dragging(&self) -> bool {
        self.moving.is_some()
    }

    /// The toolbar follows the pointer, by its chrome.
    pub fn drag_to(&mut self, p: Point) {
        let Some(grab) = self.moving else {
            return;
        };
        let at = p + grab;
        let delta = at - self.bounds.top_left();
        let (dx, dy) = (delta.x.round(), delta.y.round());
        self.bounds = self.bounds.offset(dx, dy);
        for (r, _) in &mut self.items {
            *r = r.offset(dx, dy);
        }
        self.placed = Some(self.bounds.top_left());
    }

    /// A slider is being dragged.
    pub fn capturing(&self) -> bool {
        self.slider.is_some()
    }

    /// The dragged slider's value at `p`.
    pub fn slider_to(&mut self, p: Point) -> Option<ToolbarAction> {
        let (r, w) = self.items.get(self.slider?)?;
        let Widget::Slider { id, .. } = w else {
            return None;
        };
        Some(ToolbarAction::Slider(
            *id,
            w.slider_value(*r, self.scale, p.x)?,
        ))
    }

    /// The button came up: a slider or toolbar drag ends.
    pub fn release(&mut self) {
        self.slider = None;
        self.moving = None;
    }

    /// The mouse capture was lost.
    pub fn end_drag(&mut self) {
        self.release();
    }

    pub fn draw(&self, p: &Painter) {
        let s = self.scale;
        let t = &self.theme;
        p.fill_rounded(self.bounds, 6.0 * s, t.panel);
        p.stroke_rounded(self.bounds.inflate(-0.5, -0.5), 6.0 * s, t.border, 1.0);
        for (i, (r, w)) in self.items.iter().enumerate() {
            w.draw(p, *r, s, t, self.hover == Some(i) || self.slider == Some(i));
        }
        if let Some(f) = &self.fonts {
            self.draw_fonts(p, f);
        } else if self.tooltip {
            self.draw_tooltip(p);
        }
    }

    fn draw_fonts(&self, p: &Painter, f: &FontList) {
        let s = self.scale;
        let t = &self.theme;
        p.fill_rect(f.rect, t.panel.with_alpha(0xFF));
        p.stroke_rect(f.rect.inflate(-0.5, -0.5), t.border, 1.0);
        p.push_clip(f.rect);
        let end = (f.first + FONT_ROWS).min(f.fonts.len());
        for i in f.first..end {
            let r = f.row_rect(i, s);
            if f.current == Some(i) {
                p.fill_rect(r, t.active);
            } else if f.hover == Some(i) {
                p.fill_rect(r, t.hover);
            }
            let font = Font {
                family: &f.fonts[i],
                size: 13.0 * s,
                bold: false,
                italic: false,
                strikethrough: false,
            };
            draw_text_left(p, &f.fonts[i], r.inflate(-6.0 * s, 0.0), &font, t.fg);
        }
        p.pop_clip();
    }

    fn draw_tooltip(&self, p: &Painter) {
        let Some((r, w)) = self.hover.and_then(|i| self.items.get(i)) else {
            return;
        };
        let Some(tip) = w.tip() else {
            return;
        };
        let s = self.scale;
        let font = Font::ui(12.0 * s);
        let size = measure_text(tip, &font);
        let (w, h) = (size.width + 12.0 * s, size.height + 6.0 * s);
        let mut y = self.bounds.bottom() + 4.0 * s;
        if y + h > self.monitor.bottom() {
            y = self.bounds.top() - h - 4.0 * s;
        }
        let x = r.x.min(self.monitor.right() - w).max(self.monitor.left());
        let box_ = Rect::new(x.round(), y.round(), w, h);
        p.fill_rounded(box_, 3.0 * s, Color::from_argb(0xF0, 0x30, 0x30, 0x30));
        p.stroke_rounded(box_.inflate(-0.5, -0.5), 3.0 * s, self.theme.border, 1.0);
        p.text_centered(tip, box_, &font, Color::WHITE);
    }
}

/// The C# placement: right-aligned under the region, above it when there is no room below,
/// inside it at the bottom as a last resort; held on the monitor, on whole pixels.
fn default_place(region: Rect, monitor: Rect, width: f64, height: f64, s: f64) -> Point {
    let gap = 8.0 * s;
    let x = region.right() - width;
    let mut y = region.bottom() + gap;
    if y + height > monitor.bottom() {
        y = region.top() - height - gap; // above
    }
    if y < monitor.top() + 4.0 {
        y = (region.bottom() - height - gap).max(monitor.top() + 4.0); // inside, bottom
    }
    clamp_into(Point::new(x, y), width, height, monitor)
}

fn clamp_into(at: Point, width: f64, height: f64, monitor: Rect) -> Point {
    let x = at.x.clamp(
        monitor.left() + 4.0,
        (monitor.right() - width - 4.0).max(monitor.left() + 4.0),
    );
    let y = at.y.clamp(
        monitor.top() + 4.0,
        (monitor.bottom() - height - 4.0).max(monitor.top() + 4.0),
    );
    Point::new(x.round(), y.round())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn sits_under_the_region_right_aligned() {
        let region = Rect::new(800.0, 100.0, 900.0, 400.0);
        let at = default_place(region, MONITOR, 600.0, 80.0, 1.0);
        assert_eq!(at.x + 600.0, region.right());
        assert!(at.y > region.bottom());
    }

    #[test]
    fn goes_above_when_there_is_no_room_below() {
        let region = Rect::new(100.0, 600.0, 900.0, 470.0);
        let at = default_place(region, MONITOR, 600.0, 80.0, 1.0);
        assert!(at.y + 80.0 < region.top());
    }

    #[test]
    fn tucks_inside_when_neither_fits_and_stays_on_the_monitor() {
        let region = Rect::new(0.0, 0.0, 100.0, 1080.0);
        let at = default_place(region, MONITOR, 600.0, 80.0, 1.0);
        assert!(at.x >= 4.0 && at.x + 600.0 <= MONITOR.right());
        assert!(at.y + 80.0 <= MONITOR.bottom());
    }

    #[test]
    fn the_font_list_scrolls_within_its_fonts() {
        let mut list = FontList {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            fonts: (0..30).map(|i| i.to_string()).collect(),
            first: 0,
            current: None,
            hover: None,
        };
        list.scroll(-3);
        assert_eq!(list.first, 0);
        list.scroll(100);
        assert_eq!(list.first, 30 - FONT_ROWS);
        list.reveal(2);
        assert_eq!(list.first, 2);
    }
}
