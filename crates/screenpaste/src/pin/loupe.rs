//! A pin's magnifier and colour picker (C# `PinWindow.Loupe.cs` and `PinLoupe.cs`,
//! Snipaste's Alt on a pin): an Alt tap turns it on and off. While it is on it follows the
//! cursor over the pin, C copies the colour under the cursor as it is written and a Shift
//! tap cycles the format (HEX, RGB, HSV), as in the capture; W/A/S/D move the cursor a
//! pixel at a time to pick exactly. The colours are the image's as the pin shows it
//! (turned, flipped, grey or inverted) at its own resolution, not the screen's scaled
//! pixels. It goes off when the pin loses the focus, as the keys then go elsewhere.
//!
//! The loupe itself is a small topmost layered window that never takes the focus or a
//! click, so the pin keeps the keys and the mouse.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::color_format::{self, ColorFormatKind};
use screenpaste_core::geom::{Matrix, PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::pin_geometry;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WM_MOUSEACTIVATE, WM_NCHITTEST,
    WNDCLASS_STYLES, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use super::Pin;
use super::render::LayeredSurface;
use crate::app;
use crate::gfx::bitmap_of;
use crate::gfx::paint::{Font, Painter, measure_text};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler};
use crate::win::{clipboard, screen};

/// 30x22 source px shown at 6x: 180x132 DIPs (C# `SourceWidth`, `SourceHeight`, `Zoom`).
const SOURCE_W: i32 = 30;
const SOURCE_H: i32 = 22;
const ZOOM: f64 = 6.0;
const CENTRE_X: i32 = SOURCE_W / 2;
const CENTRE_Y: i32 = SOURCE_H / 2;
/// The view with its one-DIP white border, and the readout below it (DIPs).
const WIDTH_DIP: f64 = SOURCE_W as f64 * ZOOM + 2.0;
const VIEW_H_DIP: f64 = SOURCE_H as f64 * ZOOM + 2.0;
const PAD_TOP: f64 = 6.0;
const PAD_BOTTOM: f64 = 7.0;
const LINE_13: f64 = 16.0;
const LINE_11: f64 = 15.0;
const COLOUR_ROW_GAP: f64 = 2.0;
const HINT_GAP: f64 = 4.0;
const SWATCH: f64 = 13.0;
const SWATCH_GAP: f64 = 6.0;
const HEIGHT_DIP: f64 = VIEW_H_DIP
    + PAD_TOP
    + LINE_13
    + COLOUR_ROW_GAP
    + LINE_13
    + HINT_GAP
    + 2.0 * LINE_11
    + PAD_BOTTOM;
/// Between the cursor and the loupe.
const GAP_DIP: f64 = 20.0;
const CROSS: Color = Color::from_argb(0x50, 0x3D, 0xA9, 0xFC);
const PANEL: Color = Color::from_argb(0xCC, 0x1E, 0x1E, 0x1E);
const HINT: Color = Color::from_argb(0xCC, 0xFF, 0xFF, 0xFF);
const SWATCH_STROKE: Color = Color::from_argb(0x66, 0xFF, 0xFF, 0xFF);

const LOUPE_CLASS: ClassSpec = ClassSpec {
    style: WNDCLASS_STYLES(0),
    app_icon: false,
    ..ClassSpec::new("ScreenPaste.PinLoupe")
};

/// The loupe window's handler: it never takes a click or the focus.
struct LoupeHandler;

impl Handler for LoupeHandler {
    fn handle(&mut self, _: HWND, msg: u32, _: WPARAM, _: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCHITTEST => Some(LRESULT(HTTRANSPARENT as isize)),
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            _ => None,
        }
    }
}

/// The magnifier window, made the first time the loupe shows.
struct LoupeWindow {
    hwnd: HWND,
    surface: LayeredSurface,
}

/// What the loupe shows for one cursor position.
struct LoupeView<'a> {
    pixels: &'a BgraImage,
    position: String,
    colour: Color,
    colour_text: String,
}

impl LoupeWindow {
    fn create() -> Option<LoupeWindow> {
        let created = window::create(
            &CreateSpec {
                class: &LOUPE_CLASS,
                title: "ScreenPaste Loupe",
                ex_style: WS_EX_LAYERED
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                style: WS_POPUP,
                bounds: PixelRect::new(0, 0, 1, 1),
                owner: None,
            },
            Rc::new(RefCell::new(LoupeHandler)),
        );
        match created {
            Ok(hwnd) => Some(LoupeWindow {
                hwnd,
                surface: LayeredSurface::default(),
            }),
            Err(e) => {
                app::log_error(&format!("creating the pin loupe failed: {e}"));
                None
            }
        }
    }

    /// Below and right of the cursor, flipped near the monitor's edges, and above the pins.
    fn show(&mut self, view: &LoupeView<'_>, cursor: Point) {
        let monitor = screen::monitor_at(cursor.x as i32, cursor.y as i32);
        let scale = monitor.scale.max(0.5);
        let (w, h) = (
            (WIDTH_DIP * scale).round() as i32,
            (HEIGHT_DIP * scale).round() as i32,
        );
        let at = pin_geometry::loupe_at(
            cursor,
            f64::from(w),
            f64::from(h),
            monitor.bounds.to_rect(),
            GAP_DIP * scale,
        );
        let bounds = PixelRect::new(at.x.round() as i32, at.y.round() as i32, w, h);
        let mut draw = |p: &Painter, _generation: u64| draw_loupe(p, view, scale);
        if !self.surface.render(self.hwnd, bounds, 1.0, &mut draw) {
            return;
        }
        // SAFETY: raising our own window above the pins, without activating it.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    fn hide(&self) {
        // SAFETY: hiding our own window.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for LoupeWindow {
    fn drop(&mut self) {
        // SAFETY: destroying our own window, once.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The enlarged pixels, with a crosshair stopping short of the centre cell so the inspected
/// pixel keeps its true colour, and that cell outlined; below it the position, the colour
/// and the keys, as the capture's loupe has them. Drawn in DIPs at `scale`.
fn draw_loupe(p: &Painter, view: &LoupeView<'_>, scale: f64) {
    p.set_transform(&Matrix::scaling(scale, scale));
    let view_w = f64::from(SOURCE_W) * ZOOM;
    let view_h = f64::from(SOURCE_H) * ZOOM;
    p.fill_rect(Rect::new(0.0, 0.0, WIDTH_DIP, VIEW_H_DIP), Color::WHITE);
    let pixels_at = Rect::new(1.0, 1.0, view_w, view_h);
    p.fill_rect(pixels_at, Color::BLACK);
    if let Ok(bmp) = bitmap_of(p.target(), view.pixels) {
        p.bitmap(&bmp, pixels_at, None, 1.0, false);
    }
    let (cx, cy) = (
        pixels_at.x + f64::from(CENTRE_X) * ZOOM,
        pixels_at.y + f64::from(CENTRE_Y) * ZOOM,
    );
    let (vx, vy) = (pixels_at.x, pixels_at.y);
    p.fill_rect(Rect::new(cx, vy, ZOOM, cy - vy), CROSS);
    p.fill_rect(
        Rect::new(cx, cy + ZOOM, ZOOM, pixels_at.bottom() - cy - ZOOM),
        CROSS,
    );
    p.fill_rect(Rect::new(vx, cy, cx - vx, ZOOM), CROSS);
    p.fill_rect(
        Rect::new(cx + ZOOM, cy, pixels_at.right() - cx - ZOOM, ZOOM),
        CROSS,
    );
    p.stroke_rect(
        Rect::new(cx, cy, ZOOM, ZOOM).inflate(-0.5, -0.5),
        Color::WHITE,
        1.0,
    );

    let readout = Rect::new(0.0, VIEW_H_DIP, WIDTH_DIP, HEIGHT_DIP - VIEW_H_DIP);
    p.fill_rect(readout, PANEL);
    let mono = Font {
        family: "Consolas",
        ..Font::ui(13.0)
    };
    let mut y = readout.y + PAD_TOP;
    p.text_centered(
        &view.position,
        Rect::new(0.0, y, WIDTH_DIP, LINE_13),
        &mono,
        Color::WHITE,
    );
    y += LINE_13 + COLOUR_ROW_GAP;
    let text = measure_text(&view.colour_text, &mono);
    let x0 = (WIDTH_DIP - (SWATCH + SWATCH_GAP + text.width)) / 2.0;
    let swatch = Rect::new(x0, y + (LINE_13 - SWATCH) / 2.0, SWATCH, SWATCH);
    p.fill_rect(swatch, view.colour);
    p.stroke_rect(swatch.inflate(-0.5, -0.5), SWATCH_STROKE, 1.0);
    p.text_at(
        &view.colour_text,
        Point::new(x0 + SWATCH + SWATCH_GAP, y + (LINE_13 - text.height) / 2.0),
        &mono,
        Color::WHITE,
    );
    y += LINE_13 + HINT_GAP;
    let hint = Font::ui(11.0);
    p.text_centered(
        &loc::t("mag.copy"),
        Rect::new(0.0, y, WIDTH_DIP, LINE_11),
        &hint,
        HINT,
    );
    y += LINE_11;
    p.text_centered(
        &loc::t("mag.format"),
        Rect::new(0.0, y, WIDTH_DIP, LINE_11),
        &hint,
        HINT,
    );
    p.set_transform(&Matrix::IDENTITY);
}

/// The `SOURCE_W` x `SOURCE_H` pixels of `image` around (`x`, `y`), that pixel in the
/// centre cell; outside the image they are transparent, so the view's black shows.
pub(super) fn pixels_around(image: &BgraImage, x: i32, y: i32) -> BgraImage {
    let mut out = BgraImage::new(SOURCE_W as u32, SOURCE_H as u32);
    let stride = image.stride();
    let out_stride = out.stride();
    let (iw, ih) = (image.width() as i32, image.height() as i32);
    for j in 0..SOURCE_H {
        let sy = y - CENTRE_Y + j;
        if sy < 0 || sy >= ih {
            continue;
        }
        for i in 0..SOURCE_W {
            let sx = x - CENTRE_X + i;
            if sx < 0 || sx >= iw {
                continue;
            }
            let from = sy as usize * stride + sx as usize * 4;
            let to = j as usize * out_stride + i as usize * 4;
            let px: [u8; 4] = [
                image.pixels()[from],
                image.pixels()[from + 1],
                image.pixels()[from + 2],
                image.pixels()[from + 3],
            ];
            out.pixels_mut()[to..to + 4].copy_from_slice(&px);
        }
    }
    out
}

/// The image as the pin shows it (turned, flipped, with its effects), with what it was
/// made from, kept while the loupe is on.
struct ShownPixels {
    effected: Arc<BgraImage>,
    orientation: Matrix,
    image: Arc<BgraImage>,
}

#[derive(Default)]
pub(super) struct LoupeState {
    pub(super) on: bool,
    format: ColorFormatKind,
    /// The colour under the cursor, while the loupe shows one.
    colour: Option<Color>,
    window: Option<LoupeWindow>,
    shown: Option<ShownPixels>,
}

impl Pin {
    /// The loupe is on and shows a pixel, so C has a colour to copy.
    pub(super) fn loupe_showing(&self) -> bool {
        self.loupe.on && self.loupe.colour.is_some()
    }

    pub(super) fn set_loupe(&mut self, on: bool) {
        self.loupe.on = on;
        if on {
            self.update_loupe();
            return;
        }
        self.hide_loupe();
        self.loupe.shown = None; // a large image's copy is not kept for nothing
    }

    pub(super) fn hide_loupe(&mut self) {
        self.loupe.colour = None;
        if let Some(w) = &self.loupe.window {
            w.hide();
        }
    }

    /// The pin is going: so is its loupe.
    pub(super) fn close_loupe(&mut self) {
        self.loupe.on = false;
        self.loupe.colour = None;
        self.loupe.shown = None;
        self.loupe.window = None;
    }

    /// Show the pixel under the cursor, or hide the loupe while the cursor is off the image.
    pub(super) fn update_loupe(&mut self) {
        if !self.loupe.on || self.closed || !self.is_visible() {
            return;
        }
        let (x, y) = screen::cursor_pos();
        let cursor = Point::new(f64::from(x), f64::from(y));
        let Some((px, py)) = self.pixel_at_cursor(cursor) else {
            self.hide_loupe();
            return;
        };
        let shown = self.current_shown_pixels();
        let Some(c) = shown.pixel(px, py) else {
            self.hide_loupe();
            return;
        };
        let colour = Color::from_rgb(c.r, c.g, c.b);
        self.loupe.colour = Some(colour);
        if self.loupe.window.is_none() {
            self.loupe.window = LoupeWindow::create();
        }
        let pixels = pixels_around(&shown, px, py);
        let view = LoupeView {
            pixels: &pixels,
            position: format!("({px}, {py})"),
            colour,
            colour_text: color_format::format(colour, self.loupe.format),
        };
        if let Some(w) = self.loupe.window.as_mut() {
            w.show(&view, cursor);
        }
    }

    /// The pixel of the image as turned under `cursor`, in the whole pin or in a
    /// thumbnail's part of it; `None` off the image.
    fn pixel_at_cursor(&self, cursor: Point) -> Option<(i32, i32)> {
        let shown = self.image_rect();
        let (sx, sy) = self.display_scale();
        let (w, h) = self.turned_source_size();
        let part = self
            .thumb
            .view
            .map_or(Rect::new(0.0, 0.0, f64::from(w), f64::from(h)), |v| v.crop);
        let offset = cursor - shown.top_left().to_vector();
        pin_geometry::pixel_at(offset, sx, sy, part)
    }

    /// The shown image's pixels, made again only when the content, the turn, a flip or an
    /// effect has changed it.
    fn current_shown_pixels(&mut self) -> Arc<BgraImage> {
        let effected = self.effected();
        let orientation = self.state.orientation();
        if let Some(kept) = &self.loupe.shown {
            if Arc::ptr_eq(&kept.effected, &effected) && kept.orientation == orientation {
                return Arc::clone(&kept.image);
            }
        }
        let image = self.state.orient(&effected);
        self.loupe.shown = Some(ShownPixels {
            effected,
            orientation,
            image: Arc::clone(&image),
        });
        image
    }

    /// C: the colour under the cursor, as the loupe writes it.
    pub(super) fn copy_loupe_colour(&self) {
        if let Some(colour) = self.loupe.colour {
            clipboard::set_text(
                Some(app::main_hwnd()),
                &color_format::format(colour, self.loupe.format),
            );
        }
    }

    /// A Shift tap: the next colour format, HEX, RGB, HSV.
    pub(super) fn cycle_loupe_format(&mut self) {
        self.loupe.format = self.loupe.format.next();
        self.update_loupe();
    }

    /// A content change makes the kept pixels stale.
    pub(super) fn forget_shown_pixels(&mut self) {
        self.loupe.shown = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_pixel_lands_in_the_centre_cell() {
        let mut image = BgraImage::new(40, 40);
        let at = (20usize * image.stride()) + 20 * 4;
        image.pixels_mut()[at..at + 4].copy_from_slice(&[1, 2, 3, 255]);

        let around = pixels_around(&image, 20, 20);

        assert_eq!(
            around.pixel(CENTRE_X, CENTRE_Y),
            Some(Color::from_rgb(3, 2, 1))
        );
    }

    #[test]
    fn pixels_off_the_image_stay_transparent() {
        let image = BgraImage::filled(4, 4, Color::WHITE);

        let around = pixels_around(&image, 0, 0);

        assert_eq!(around.pixel(CENTRE_X, CENTRE_Y), Some(Color::WHITE));
        assert_eq!(around.pixel(CENTRE_X - 1, CENTRE_Y).map(|c| c.a), Some(0));
        assert_eq!(around.pixel(CENTRE_X + 3, CENTRE_Y + 3), Some(Color::WHITE));
        assert_eq!(around.pixel(CENTRE_X + 4, CENTRE_Y).map(|c| c.a), Some(0));
    }
}
