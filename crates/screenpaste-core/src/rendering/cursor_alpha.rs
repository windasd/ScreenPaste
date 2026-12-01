//! Port of the pure parts of `src/ScreenPaste/Native/CursorSnapshot.cs`: `RecoverAlpha`,
//! the snapshot's data, and `CursorPlacement`. Finding and drawing the pointer
//! (GetCursorInfo, DrawIconEx) is Win32 and stays in the Windows app, which draws the cursor
//! on black and on white and hands both renders to [`CursorSnapshot::from_renders`].
//!
//! The mouse pointer as it looked when a capture began (a GDI screen copy leaves it out), so
//! ` / ! can show it in the snip: its image with real alpha, and where that image's top-left
//! sat in physical screen px. Taken before the overlay exists, whose own cursor would
//! otherwise be the one captured.

use std::sync::Arc;

use crate::geom::{PixelRect, Point};
use crate::image::BgraImage;

/// The pointer at the start of a capture: its image (premultiplied, one unit a pixel) and its
/// top-left in physical screen px.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorSnapshot {
    pub image: Arc<BgraImage>,
    pub screen_x: i32,
    pub screen_y: i32,
}

impl CursorSnapshot {
    /// The snapshot of a `width` x `height` pointer drawn once on black and once on white
    /// (BGRA bytes, alpha meaningless), whose top-left is at (`screen_x`, `screen_y`); `None`
    /// when the renders do not match the size.
    pub fn from_renders(
        width: u32,
        height: u32,
        on_black: &[u8],
        on_white: &[u8],
        screen_x: i32,
        screen_y: i32,
    ) -> Option<CursorSnapshot> {
        let image = BgraImage::from_pixels(width, height, recover_alpha(on_black, on_white))?;
        Some(CursorSnapshot {
            image: Arc::new(image),
            screen_x,
            screen_y,
        })
    }

    /// The image's top-left in overlay-local px.
    pub fn local_to(&self, screen: PixelRect) -> Point {
        placement::local_to(self.screen_x, self.screen_y, screen)
    }
}

/// Premultiplied BGRA from the same image drawn on black and on white. A pixel of colour c
/// and alpha a gives c·a on black and c·a + 255·(1-a) on white, so the difference is the part
/// of the background still showing. An inverting pixel (a monochrome cursor's XOR part) is
/// lighter on black than on white and comes out opaque white.
pub fn recover_alpha(on_black: &[u8], on_white: &[u8]) -> Vec<u8> {
    on_black
        .chunks_exact(4)
        .zip(on_white.chunks_exact(4))
        .flat_map(|(black, white)| {
            let seen = (0..3)
                .map(|c| i32::from(white[c]) - i32::from(black[c]))
                .fold(0, i32::max);
            let alpha = (255 - seen.clamp(0, 255)) as u8;
            [
                black[0].min(alpha),
                black[1].min(alpha),
                black[2].min(alpha),
                alpha,
            ]
        })
        .collect()
}

/// Where the pointer's image goes: screen to overlay to area coordinates (C#
/// `CursorPlacement`).
pub mod placement {
    use crate::geom::{PixelRect, Point, Rect};

    /// The image's top-left for a pointer at (`pointer_x`, `pointer_y`): the hotspot (the
    /// arrow's tip) sits on the pointer.
    pub fn top_left(pointer_x: i32, pointer_y: i32, hotspot_x: i32, hotspot_y: i32) -> (i32, i32) {
        (pointer_x - hotspot_x, pointer_y - hotspot_y)
    }

    /// A physical screen point in overlay-local (0,0)-origin px of the virtual `screen`.
    pub fn local_to(screen_x: i32, screen_y: i32, screen: PixelRect) -> Point {
        Point::new(
            f64::from(screen_x) - f64::from(screen.x),
            f64::from(screen_y) - f64::from(screen.y),
        )
    }

    /// The image's rectangle in `region`'s own coordinates, which may hang over its edges
    /// (drawing clips it), or `None` when none of it falls inside. `top_left` and `region`
    /// share the screenshot's px.
    pub fn in_region(top_left: Point, width: i32, height: i32, region: PixelRect) -> Option<Rect> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let at = Rect::new(
            top_left.x - f64::from(region.x),
            top_left.y - f64::from(region.y),
            f64::from(width),
            f64::from(height),
        );
        let overlaps = at.right() > 0.0
            && at.bottom() > 0.0
            && at.x < f64::from(region.width)
            && at.y < f64::from(region.height);
        overlaps.then_some(at)
    }
}

#[cfg(test)]
mod tests {
    //! ` / ! show the mouse pointer as it was when the capture began. Its image is drawn with
    //! the hotspot (the arrow's tip) where the pointer was, and only the part over the area
    //! reaches the snip. The image itself is recovered from two renderings, on black and on
    //! white, which is where the alpha a GDI draw loses comes back from.

    use super::placement::{in_region, local_to, top_left};
    use super::*;
    use crate::geom::Rect;

    const AREA: PixelRect = PixelRect::new(100, 100, 400, 300);

    // ---------------------------------------------------------------- hotspot ---

    #[test]
    fn top_left_moves_the_image_up_and_left_by_its_hotspot() {
        let (x, y) = top_left(500, 300, 11, 7);

        assert_eq!(489, x);
        assert_eq!(293, y);
    }

    #[test]
    fn top_left_with_the_hotspot_in_the_corner_is_the_pointer_itself() {
        assert_eq!((-1200, 40), top_left(-1200, 40, 0, 0));
    }

    #[test]
    fn local_to_maps_the_screen_position_into_the_overlay() {
        let screen = PixelRect::new(-1920, -200, 3840, 1280);

        let local = local_to(-1000, 100, screen);

        assert_eq!(Point::new(920.0, 300.0), local);
    }

    #[test]
    fn a_snapshot_maps_its_top_left_into_the_overlay() {
        let snapshot = CursorSnapshot {
            image: Arc::new(BgraImage::new(1, 1)),
            screen_x: -1000,
            screen_y: 100,
        };

        assert_eq!(
            Point::new(920.0, 300.0),
            snapshot.local_to(PixelRect::new(-1920, -200, 3840, 1280))
        );
    }

    // ---------------------------------------------------------------- in the area ---

    #[test]
    fn in_region_inside_the_area_is_region_local() {
        let at = in_region(Point::new(150.0, 120.0), 32, 32, AREA);

        assert_eq!(Some(Rect::new(50.0, 20.0, 32.0, 32.0)), at);
    }

    #[test]
    fn in_region_partly_outside_the_top_left_still_lands_hanging_over_the_edge() {
        let at = in_region(Point::new(90.0, 95.0), 32, 32, AREA);

        assert_eq!(Some(Rect::new(-10.0, -5.0, 32.0, 32.0)), at);
    }

    #[test]
    fn in_region_partly_outside_the_bottom_right_still_lands() {
        let at = in_region(Point::new(490.0, 390.0), 32, 32, AREA);

        assert_eq!(Some(Rect::new(390.0, 290.0, 32.0, 32.0)), at);
    }

    #[test]
    fn in_region_entirely_outside_is_nothing() {
        for (x, y) in [
            (50.0, 50.0),   // above and to the left
            (500.0, 150.0), // just past the right edge
            (150.0, 400.0), // just below the bottom edge
            (68.0, 150.0),  // its right edge touches the area's left edge
        ] {
            assert_eq!(
                None,
                in_region(Point::new(x, y), 32, 32, AREA),
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn in_region_an_empty_image_is_nothing() {
        assert_eq!(None, in_region(Point::new(150.0, 150.0), 0, 32, AREA));
    }

    // ---------------------------------------------------------------- alpha ---

    /// GDI leaves alpha at 0.
    fn bgr(pixels: &[(u8, u8, u8)]) -> Vec<u8> {
        pixels.iter().flat_map(|&(b, g, r)| [b, g, r, 0]).collect()
    }

    #[test]
    fn recover_alpha_an_opaque_pixel_looks_the_same_on_both_backgrounds() {
        let pbgra = recover_alpha(&bgr(&[(10, 20, 30)]), &bgr(&[(10, 20, 30)]));

        assert_eq!(vec![10, 20, 30, 255], pbgra);
    }

    #[test]
    fn recover_alpha_a_clear_pixel_is_the_background_itself() {
        let pbgra = recover_alpha(&bgr(&[(0, 0, 0)]), &bgr(&[(255, 255, 255)]));

        assert_eq!(vec![0, 0, 0, 0], pbgra);
    }

    #[test]
    fn recover_alpha_a_half_shadow_keeps_its_alpha_premultiplied() {
        // 50% black: c*a + bg*(1-a) gives 0 on black and 128 on white.
        let pbgra = recover_alpha(&bgr(&[(0, 0, 0)]), &bgr(&[(128, 128, 128)]));

        assert_eq!(vec![0, 0, 0, 127], pbgra);
    }

    #[test]
    fn recover_alpha_an_inverting_pixel_becomes_opaque_white() {
        // A monochrome cursor's XOR part: white over black, black over white.
        let pbgra = recover_alpha(&bgr(&[(255, 255, 255)]), &bgr(&[(0, 0, 0)]));

        assert_eq!(vec![255, 255, 255, 255], pbgra);
    }

    #[test]
    fn recover_alpha_never_lets_a_colour_exceed_its_alpha() {
        // Rounding in the GDI blend can leave a channel a step above what the alpha allows.
        let pbgra = recover_alpha(&bgr(&[(130, 0, 0)]), &bgr(&[(255, 128, 128)]));

        assert!(pbgra[0] <= pbgra[3]);
        assert_eq!(127, pbgra[3]);
    }

    #[test]
    fn recover_alpha_works_pixel_by_pixel() {
        let pbgra = recover_alpha(
            &bgr(&[(0, 0, 0), (10, 20, 30)]),
            &bgr(&[(255, 255, 255), (10, 20, 30)]),
        );

        assert_eq!(vec![0, 0, 0, 0, 10, 20, 30, 255], pbgra);
    }

    #[test]
    fn from_renders_builds_the_snapshot_or_turns_away_a_wrong_size() {
        let on_black = bgr(&[(10, 20, 30)]);
        let on_white = bgr(&[(10, 20, 30)]);

        let snapshot = CursorSnapshot::from_renders(1, 1, &on_black, &on_white, 5, 6).unwrap();

        assert_eq!(&[10, 20, 30, 255], snapshot.image.pixels());
        assert_eq!((5, 6), (snapshot.screen_x, snapshot.screen_y));
        assert_eq!(
            None,
            CursorSnapshot::from_renders(2, 1, &on_black, &on_white, 0, 0)
        );
    }
}
