//! The pixel loupe (C# `UpdateMagnifier`, `PositionMagnifier`, `CopyMagColor`): it follows the
//! cursor while framing and throughout editing, a 6x view of 30×22 screenshot pixels with a
//! translucent crosshair and a white box on the hovered pixel, plus a readout of the position
//! and colour with the copy / format hints. C copies the colour, a Shift tap cycles its
//! notation, and Alt+C (tools.rs) says "picked" on it for a moment.

use screenpaste_core::color::Color;
use screenpaste_core::editor::color_format::{self, ColorFormatKind};
use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::settings::loc;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::Overlay;
use crate::app;
use crate::gfx::paint::{Font, Painter};
use crate::win::{clipboard, screen};

/// The loupe shows 30×22 source pixels at 6x (C# `MagSrcW` / `MagSrcH` / `MagZoom`).
const SRC_W: i32 = 30;
const SRC_H: i32 = 22;
const ZOOM: f64 = 6.0;
/// The readout panel's width and height at 100%.
const INFO_W: f64 = 182.0;
const INFO_H: f64 = 84.0;
/// How far from the cursor it sits, at 100%.
const GAP: f64 = 20.0;

const CROSS: Color = Color::from_argb(0x50, 0x3D, 0xA9, 0xFC);
const PANEL: Color = Color::from_argb(0xCC, 0x1E, 0x1E, 0x1E);
const HINT: Color = Color::from_argb(0xCC, 0xFF, 0xFF, 0xFF);

/// The loupe's state.
#[derive(Debug, Default)]
pub(super) struct Loupe {
    /// Shown once the pointer has moved over the overlay.
    pub visible: bool,
    pub format: ColorFormatKind,
    /// Alt+C picked the colour: the first hint says so for a moment.
    pub picked: bool,
}

impl Overlay {
    /// The screenshot pixel under the cursor, held on the screenshot.
    fn loupe_pixel(&self) -> (i32, i32) {
        let x = (self.cursor.x.round() as i32).clamp(0, self.shot.width() as i32 - 1);
        let y = (self.cursor.y.round() as i32).clamp(0, self.shot.height() as i32 - 1);
        (x, y)
    }

    /// The colour of the pixel under the cursor.
    pub(super) fn loupe_color(&self) -> Option<Color> {
        let (x, y) = self.loupe_pixel();
        self.shot.pixel(x, y).map(|c| c.with_alpha(255))
    }

    /// C: copy the colour as the readout writes it.
    pub(super) fn copy_loupe_color(&self) {
        let Some(c) = self.loupe_color() else {
            return;
        };
        if !clipboard::set_text(Some(self.hwnd), &color_format::format(c, self.loupe.format)) {
            // Diagnosable rather than silent: clipboard failures land in crash.log.
            app::log_error("loupe colour copy failed: the clipboard is busy");
        }
    }
}

/// Draw the loupe beside the cursor, flipped to stay on the cursor's monitor.
pub(super) fn draw(o: &Overlay, p: &Painter, shot: &ID2D1Bitmap) {
    let (px, py) = o.loupe_pixel();
    let monitor = screen::monitor_at(px + o.screen.x, py + o.screen.y);
    let s = monitor.scale;
    let mon = Rect::new(
        (monitor.bounds.x - o.screen.x) as f64,
        (monitor.bounds.y - o.screen.y) as f64,
        monitor.bounds.width as f64,
        monitor.bounds.height as f64,
    );
    let (view_w, view_h) = (f64::from(SRC_W) * ZOOM, f64::from(SRC_H) * ZOOM);
    let (w, h) = (INFO_W * s, (view_h + 2.0 + INFO_H) * s);
    let gap = GAP * s;
    let mut x = f64::from(px) + gap;
    if x + w > mon.right() {
        x = f64::from(px) - gap - w;
    }
    let mut y = f64::from(py) + gap;
    if y + h > mon.bottom() {
        y = f64::from(py) - gap - h;
    }
    let (x, y) = (x.max(mon.x + 2.0).round(), y.max(mon.y + 2.0).round());

    // The magnified view: the crop stays inside the screenshot; the marker shifts instead,
    // so the hovered pixel is always the one outlined, even at screen edges.
    let zoom = ZOOM * s;
    let view = Rect::new(x + s, y + s, view_w * s, view_h * s);
    let sx = (px - SRC_W / 2).clamp(0, (o.shot.width() as i32 - SRC_W).max(0));
    let sy = (py - SRC_H / 2).clamp(0, (o.shot.height() as i32 - SRC_H).max(0));
    p.fill_rect(view.inflate(s, s), Color::WHITE);
    p.fill_rect(view, Color::BLACK);
    let src = Rect::new(sx as f64, sy as f64, f64::from(SRC_W), f64::from(SRC_H));
    p.push_clip(view);
    p.bitmap(shot, view, Some(src), 1.0, false);
    p.pop_clip();

    // Four crosshair segments stopping at the centre cell: no tint on the pixel itself.
    let (mx, my) = (
        view.x + f64::from(px - sx) * zoom,
        view.y + f64::from(py - sy) * zoom,
    );
    p.fill_rect(Rect::new(mx, view.y, zoom, my - view.y), CROSS);
    p.fill_rect(
        Rect::new(mx, my + zoom, zoom, view.bottom() - my - zoom),
        CROSS,
    );
    p.fill_rect(Rect::new(view.x, my, mx - view.x, zoom), CROSS);
    p.fill_rect(
        Rect::new(mx + zoom, my, view.right() - mx - zoom, zoom),
        CROSS,
    );
    p.stroke_rect(
        Rect::new(mx, my, zoom, zoom).inflate(-0.5, -0.5),
        Color::WHITE,
        1.0,
    );

    // The readout.
    let info = Rect::new(x, view.bottom() + s, INFO_W * s, INFO_H * s);
    p.fill_rect(info, PANEL);
    let mono = Font {
        family: "Consolas",
        size: 13.0 * s,
        bold: false,
        italic: false,
        strikethrough: false,
    };
    let hint_font = Font::ui(11.0 * s);
    let line = |top: f64, height: f64| Rect::new(info.x, info.y + top * s, info.width, height * s);
    let pos = format!("({}, {})", px + o.screen.x, py + o.screen.y);
    p.text_centered(&pos, line(5.0, 18.0), &mono, Color::WHITE);
    if let Some(c) = o.shot.pixel(px, py).map(|c| c.with_alpha(255)) {
        let text = color_format::format(c, o.loupe.format);
        let text_w = crate::gfx::paint::measure_text(&text, &mono).width;
        let row = line(24.0, 18.0);
        let total = 13.0 * s + 6.0 * s + text_w;
        let left = row.center().x - total / 2.0;
        let swatch = Rect::new(left, row.center().y - 6.5 * s, 13.0 * s, 13.0 * s);
        p.fill_rect(swatch, c);
        p.stroke_rect(swatch, Color::from_argb(0x66, 255, 255, 255), 1.0);
        p.text_at(
            &text,
            Point::new(swatch.right() + 6.0 * s, row.y),
            &mono,
            Color::WHITE,
        );
    }
    let hint1 = loc::t(if o.loupe.picked {
        "mag.picked"
    } else {
        "mag.copy"
    });
    p.text_centered(&hint1, line(46.0, 16.0), &hint_font, HINT);
    p.text_centered(&loc::t("mag.format"), line(62.0, 16.0), &hint_font, HINT);
}
