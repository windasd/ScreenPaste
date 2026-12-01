//! Where a recording happens on screen: the region the selector returns, moving it by
//! dragging the HUD frame (C# `RecordingHud.Frame_DragMove`), the frame ring and the stop bar
//! around it (`PositionFrame` / `PositionBar`), and passing the moving origin to the capture
//! thread in one atomic word.

use crate::geom::{PixelRect, Rect};

/// A selection smaller than this on either side is a stray click (C# `r.Width < 8`).
pub const MIN_REGION_SIDE: f64 = 8.0;

/// `v` clamped to `[lo, hi]`, preferring `lo` when the range is empty (a region wider than
/// the screen keeps its left edge on screen instead of panicking).
fn clamp_low(v: i32, lo: i32, hi: i32) -> i32 {
    v.min(hi).max(lo)
}

/// The recording region for a rectangle chosen in selector-local pixels (`screen`'s top-left
/// at the origin), in screen pixels; `None` when it is too small to record.
pub fn selection_region(local: &Rect, screen: &PixelRect) -> Option<PixelRect> {
    if local.width < MIN_REGION_SIDE || local.height < MIN_REGION_SIDE {
        return None;
    }
    Some(PixelRect::new(
        screen.x + local.x.round() as i32,
        screen.y + local.y.round() as i32,
        local.width.round() as i32,
        local.height.round() as i32,
    ))
}

/// The region after dragging the frame from `start_cursor` to `cursor`, kept inside `screen`.
pub fn dragged_region(
    start: &PixelRect,
    start_cursor: (i32, i32),
    cursor: (i32, i32),
    screen: &PixelRect,
) -> PixelRect {
    let x = clamp_low(
        start.x + (cursor.0 - start_cursor.0),
        screen.x,
        screen.right() - start.width,
    );
    let y = clamp_low(
        start.y + (cursor.1 - start_cursor.1),
        screen.y,
        screen.bottom() - start.height,
    );
    PixelRect::new(x, y, start.width, start.height)
}

/// The red frame's window: `border` pixels around the region, so none of its pixels are
/// inside the recorded rectangle.
pub fn frame_bounds(region: &PixelRect, border: i32) -> PixelRect {
    PixelRect::new(
        region.x - border,
        region.y - border,
        region.width + 2 * border,
        region.height + 2 * border,
    )
}

/// The stop bar's top-left: below the region (`gap` away), flipped above it when it would
/// leave the screen, and kept on screen.
pub fn bar_origin(
    region: &PixelRect,
    size: (i32, i32),
    gap: i32,
    screen: &PixelRect,
) -> (i32, i32) {
    let (w, h) = size;
    let mut y = region.bottom() + gap;
    if y + h > screen.bottom() {
        y = region.y - h - gap;
    }
    (
        clamp_low(region.x, screen.x, screen.right() - w),
        clamp_low(y, screen.y, screen.bottom() - h),
    )
}

/// A screen point packed into one `u64`, so a capture thread reads x and y together.
pub fn pack_origin(x: i32, y: i32) -> u64 {
    ((x as u32 as u64) << 32) | (y as u32 as u64)
}

/// The inverse of [`pack_origin`].
pub fn unpack_origin(packed: u64) -> (i32, i32) {
    ((packed >> 32) as u32 as i32, packed as u32 as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: PixelRect = PixelRect::new(-1920, 0, 3840, 1080);

    #[test]
    fn selection_rounds_each_edge_into_screen_pixels() {
        let r = selection_region(&Rect::new(10.4, 20.6, 100.6, 50.2), &SCREEN);
        assert_eq!(r, Some(PixelRect::new(-1910, 21, 101, 50)));
    }

    #[test]
    fn tiny_selections_are_stray_clicks() {
        assert_eq!(
            selection_region(&Rect::new(0.0, 0.0, 7.9, 100.0), &SCREEN),
            None
        );
        assert_eq!(
            selection_region(&Rect::new(0.0, 0.0, 100.0, 3.0), &SCREEN),
            None
        );
        assert!(selection_region(&Rect::new(0.0, 0.0, 8.0, 8.0), &SCREEN).is_some());
    }

    #[test]
    fn dragging_moves_by_the_cursor_delta() {
        let start = PixelRect::new(100, 100, 200, 100);
        let r = dragged_region(&start, (150, 150), (170, 140), &SCREEN);
        assert_eq!(r, PixelRect::new(120, 90, 200, 100));
    }

    #[test]
    fn dragging_stops_at_the_screen_edges() {
        let start = PixelRect::new(100, 100, 200, 100);
        let r = dragged_region(&start, (0, 0), (5_000, -5_000), &SCREEN);
        assert_eq!(r, PixelRect::new(1720, 0, 200, 100));
        let r = dragged_region(&start, (0, 0), (-9_000, 9_000), &SCREEN);
        assert_eq!(r, PixelRect::new(-1920, 980, 200, 100));
    }

    #[test]
    fn a_region_larger_than_the_screen_keeps_its_top_left_on_screen() {
        let start = PixelRect::new(-1920, 0, 5000, 2000);
        let r = dragged_region(&start, (0, 0), (300, 300), &SCREEN);
        assert_eq!((r.x, r.y), (-1920, 0));
    }

    #[test]
    fn frame_surrounds_the_region() {
        let r = frame_bounds(&PixelRect::new(10, 20, 100, 50), 3);
        assert_eq!(r, PixelRect::new(7, 17, 106, 56));
    }

    #[test]
    fn bar_sits_below_the_region_or_flips_above() {
        let region = PixelRect::new(100, 100, 400, 300);
        assert_eq!(bar_origin(&region, (150, 40), 8, &SCREEN), (100, 408));
        let low = PixelRect::new(100, 700, 400, 360);
        assert_eq!(bar_origin(&low, (150, 40), 8, &SCREEN), (100, 652));
    }

    #[test]
    fn bar_stays_on_screen() {
        let full = PixelRect::new(1700, 0, 220, 1080);
        // No room below or above: clamped onto the top edge, and pulled left.
        assert_eq!(bar_origin(&full, (300, 40), 8, &SCREEN), (1620, 0));
    }

    #[test]
    fn origins_survive_packing_including_negatives() {
        for (x, y) in [(0, 0), (-1920, 1080), (i32::MIN, i32::MAX), (5, -7)] {
            assert_eq!(unpack_origin(pack_origin(x, y)), (x, y));
        }
    }
}
