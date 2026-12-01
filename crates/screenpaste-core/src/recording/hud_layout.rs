//! How the recording HUD looks (C# `RecordingHud`): its colours, the frame's border, and the
//! layout of the stop bar (a pill holding a red dot, the elapsed time and a Stop button), in
//! physical pixels for a monitor scale (1.0 = 96 dpi).

use crate::color::Color;
use crate::geom::{Point, Rect, Size};

/// The frame, the dot and the button.
pub const RECORD_RED: Color = Color::from_rgb(0xE8, 0x1B, 0x1B);
/// The bar's fill and its hairline border.
pub const BAR_BACK: Color = Color::from_argb(0xEE, 0x1E, 0x1E, 0x1E);
pub const BAR_BORDER: Color = Color::from_argb(0x30, 0xFF, 0xFF, 0xFF);

/// The frame's thickness and the bar's distance from the region, in DIPs.
pub const FRAME_BORDER_DIP: f64 = 3.0;
pub const BAR_GAP_DIP: f64 = 8.0;
/// Font sizes of the elapsed time and the button label, in DIPs.
pub const TIME_FONT_DIP: f64 = 14.0;
pub const BUTTON_FONT_DIP: f64 = 12.0;

const PAD_LEFT: f64 = 16.0;
const PAD_TOP: f64 = 8.0;
const PAD_RIGHT: f64 = 10.0;
const PAD_BOTTOM: f64 = 8.0;
const DOT: f64 = 10.0;
const DOT_GAP: f64 = 8.0;
const BUTTON_GAP: f64 = 12.0;
const BUTTON_PAD_X: f64 = 12.0;
const BUTTON_PAD_Y: f64 = 3.0;
const CORNER: f64 = 19.0;

/// `value` DIPs in whole physical pixels at `scale`, at least one.
pub fn dip_px(value: f64, scale: f64) -> i32 {
    ((value * scale).round() as i32).max(1)
}

/// The stop bar's size and where its parts go, relative to its top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarLayout {
    pub width: i32,
    pub height: i32,
    /// Corner radius of the pill.
    pub radius: f64,
    pub dot: Rect,
    /// Top-left of the elapsed-time text.
    pub time_origin: Point,
    pub button: Rect,
}

/// Lay out the bar for measured text sizes (already at `scale`): the time label (sized for
/// its widest expected text) and the button label.
pub fn bar_layout(scale: f64, time_text: Size, button_text: Size) -> BarLayout {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let button_w = 2.0 * BUTTON_PAD_X * s + button_text.width;
    let button_h = 2.0 * BUTTON_PAD_Y * s + button_text.height;
    let content_h = (DOT * s).max(time_text.height).max(button_h);
    let width =
        (PAD_LEFT + DOT + DOT_GAP + BUTTON_GAP + PAD_RIGHT) * s + time_text.width + button_w;
    let height = (PAD_TOP + PAD_BOTTOM) * s + content_h;
    let (width, height) = (width.ceil() as i32, height.ceil() as i32);

    let middle = PAD_TOP * s + content_h / 2.0;
    let dot_x = PAD_LEFT * s;
    let time_x = dot_x + (DOT + DOT_GAP) * s;
    let button_x = time_x + time_text.width + BUTTON_GAP * s;
    BarLayout {
        width,
        height,
        radius: (CORNER * s).min(height as f64 / 2.0),
        dot: Rect::new(dot_x, middle - DOT * s / 2.0, DOT * s, DOT * s),
        time_origin: Point::new(time_x, middle - time_text.height / 2.0),
        button: Rect::new(button_x, middle - button_h / 2.0, button_w, button_h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dips_round_to_at_least_one_pixel() {
        assert_eq!(dip_px(3.0, 1.0), 3);
        assert_eq!(dip_px(3.0, 1.5), 5);
        assert_eq!(dip_px(8.0, 1.25), 10);
        assert_eq!(dip_px(0.1, 1.0), 1);
    }

    #[test]
    fn bar_at_100_percent_matches_the_wpf_layout() {
        let l = bar_layout(1.0, Size::new(38.0, 19.0), Size::new(26.0, 16.0));
        assert_eq!((l.width, l.height), (144, 38));
        assert_eq!(l.radius, 19.0);
        assert_eq!(l.dot, Rect::new(16.0, 14.0, 10.0, 10.0));
        assert_eq!(l.time_origin, Point::new(34.0, 9.5));
        assert_eq!(l.button, Rect::new(84.0, 8.0, 50.0, 22.0));
    }

    #[test]
    fn bar_scales_its_padding_with_the_monitor() {
        let l = bar_layout(2.0, Size::new(76.0, 38.0), Size::new(52.0, 32.0));
        assert_eq!((l.width, l.height), (288, 76));
        assert_eq!(l.button, Rect::new(168.0, 16.0, 100.0, 44.0));
    }

    #[test]
    fn parts_stay_inside_the_bar() {
        let l = bar_layout(1.25, Size::new(40.0, 20.0), Size::new(30.0, 15.0));
        let bar = Rect::new(0.0, 0.0, l.width as f64, l.height as f64);
        assert!(bar.contains_rect(&l.dot));
        assert!(bar.contains_rect(&l.button));
        assert!(l.radius <= l.height as f64 / 2.0);
    }

    #[test]
    fn invalid_scale_falls_back_to_100_percent() {
        let a = bar_layout(0.0, Size::new(38.0, 19.0), Size::new(26.0, 16.0));
        let b = bar_layout(1.0, Size::new(38.0, 19.0), Size::new(26.0, 16.0));
        assert_eq!(a, b);
    }
}
