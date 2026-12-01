//! Port of `src/ScreenPaste/Capture/CustomSnipRequest.cs`.

use crate::geom::PixelRect;

/// A custom snip (Snipaste's Shift+F1): the area to snip in physical screen px, and how many
/// seconds to wait first (so a menu or a hover state can be opened). Pure, so the clamping
/// is unit tested; the custom snip dialog builds one and the app runs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomSnipRequest {
    pub region: PixelRect,
    pub delay_seconds: f64,
}

impl CustomSnipRequest {
    pub const MAX_DELAY_SECONDS: f64 = 60.0;

    /// The part of `requested` that is on the virtual `screen`, with the delay clamped to
    /// 0-60 seconds; `None` when the area has no size or lies entirely off screen.
    pub fn validate(
        requested: PixelRect,
        delay_seconds: f64,
        screen: PixelRect,
    ) -> Option<CustomSnipRequest> {
        if requested.width <= 0 || requested.height <= 0 {
            return None;
        }

        let left = i64::from(requested.x).max(i64::from(screen.x));
        let top = i64::from(requested.y).max(i64::from(screen.y));
        let right = (i64::from(requested.x) + i64::from(requested.width))
            .min(i64::from(screen.x) + i64::from(screen.width));
        let bottom = (i64::from(requested.y) + i64::from(requested.height))
            .min(i64::from(screen.y) + i64::from(screen.height));
        if right <= left || bottom <= top {
            return None;
        }

        let region = PixelRect::new(
            i32::try_from(left).ok()?,
            i32::try_from(top).ok()?,
            i32::try_from(right - left).ok()?,
            i32::try_from(bottom - top).ok()?,
        );
        Some(CustomSnipRequest {
            region,
            delay_seconds: Self::clamp_delay(delay_seconds),
        })
    }

    /// 0-60 seconds; anything unreadable (NaN) is no delay.
    pub fn clamp_delay(seconds: f64) -> f64 {
        if seconds.is_nan() {
            0.0
        } else {
            seconds.clamp(0.0, Self::MAX_DELAY_SECONDS)
        }
    }
}

#[cfg(test)]
mod tests {
    //! The custom snip dialog's request (Snipaste's Shift+F1): an area in physical screen px
    //! and a delay. Validate keeps the part of the area that is on screen and turns away one
    //! with no size or entirely off screen; the delay is clamped to 0-60 seconds.

    use super::*;

    /// Two monitors: 1920x1080 at the origin, and one to the left of it.
    const SCREEN: PixelRect = PixelRect::new(-1920, 0, 3840, 1080);

    fn region_of(request: Option<CustomSnipRequest>) -> Option<PixelRect> {
        request.map(|r| r.region)
    }

    #[test]
    fn an_area_on_screen_is_kept() {
        let request =
            CustomSnipRequest::validate(PixelRect::new(100, 200, 640, 480), 3.0, SCREEN).unwrap();

        assert_eq!(PixelRect::new(100, 200, 640, 480), request.region);
        assert_eq!(3.0, request.delay_seconds);
    }

    #[test]
    fn an_area_on_the_left_monitor_is_kept() {
        let request = CustomSnipRequest::validate(PixelRect::new(-1900, 10, 300, 200), 0.0, SCREEN);

        assert_eq!(
            Some(PixelRect::new(-1900, 10, 300, 200)),
            region_of(request)
        );
    }

    #[test]
    fn an_area_partly_off_screen_is_cut_to_the_screen() {
        let request =
            CustomSnipRequest::validate(PixelRect::new(1800, 1000, 400, 300), 0.0, SCREEN);

        assert_eq!(
            Some(PixelRect::new(1800, 1000, 120, 80)),
            region_of(request)
        );
    }

    #[test]
    fn an_area_larger_than_the_screen_becomes_the_screen() {
        let request =
            CustomSnipRequest::validate(PixelRect::new(-5000, -5000, 20000, 20000), 0.0, SCREEN);

        assert_eq!(
            Some(PixelRect::new(-1920, 0, 3840, 1080)),
            region_of(request)
        );
    }

    #[test]
    fn an_area_off_screen_is_turned_away() {
        for (x, y, w, h) in [
            (5000, 100, 100, 100), // right of the screen
            (0, -500, 100, 100),   // above it
            (1920, 0, 100, 100),   // just past the right edge
        ] {
            assert_eq!(
                None,
                CustomSnipRequest::validate(PixelRect::new(x, y, w, h), 0.0, SCREEN),
                "({x}, {y}, {w}, {h})"
            );
        }
    }

    #[test]
    fn an_area_with_no_size_is_turned_away() {
        for (w, h) in [(0, 100), (100, 0), (-10, 100), (100, -10)] {
            assert_eq!(
                None,
                CustomSnipRequest::validate(PixelRect::new(10, 10, w, h), 0.0, SCREEN),
                "{w}x{h}"
            );
        }
    }

    #[test]
    fn the_delay_is_clamped_to_a_minute() {
        for (delay, expected) in [
            (-1.0, 0.0),
            (0.0, 0.0),
            (2.5, 2.5),
            (60.0, 60.0),
            (61.0, 60.0),
            (f64::NAN, 0.0),
            (f64::INFINITY, 60.0),
        ] {
            let request =
                CustomSnipRequest::validate(PixelRect::new(10, 10, 100, 100), delay, SCREEN);

            assert_eq!(Some(expected), request.map(|r| r.delay_seconds), "{delay}");
        }
    }

    #[test]
    fn the_delay_clamps_the_same_way_on_its_own() {
        assert_eq!(0.0, CustomSnipRequest::clamp_delay(-3.0));
        assert_eq!(1.5, CustomSnipRequest::clamp_delay(1.5));
        assert_eq!(
            CustomSnipRequest::MAX_DELAY_SECONDS,
            CustomSnipRequest::clamp_delay(999.0)
        );
    }
}
