//! Port of `src/ScreenPaste/Capture/SnipRegionHistory.cs`.

use crate::geom::{PixelRect, Rect};

/// The areas of the last successful snips (R / Shift+R), in physical screen px, newest
/// first. The app owns one for its lifetime (never persisted) and hands it to every overlay
/// through the capture request. A cursor walks it: R steps back to older areas and Shift+R
/// the other way, both wrapping around, and each capture starts again from the newest.
#[derive(Debug, Clone, PartialEq)]
pub struct SnipRegionHistory {
    /// Newest first.
    regions: Vec<Rect>,
    capacity: usize,
    /// `None`: nothing applied yet this capture.
    position: Option<usize>,
}

impl Default for SnipRegionHistory {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

impl SnipRegionHistory {
    pub const DEFAULT_CAPACITY: usize = 8;

    pub fn new(capacity: usize) -> Self {
        Self {
            regions: Vec::new(),
            capacity,
            position: None,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// Newest first.
    pub fn regions(&self) -> &[Rect] {
        &self.regions
    }

    /// The last successful snip's area, if any.
    pub fn latest(&self) -> Option<Rect> {
        self.regions.first().copied()
    }

    /// Remember a successful snip's area. A repeat of the newest collapses into it; past the
    /// capacity the oldest goes. The cursor starts again from the newest.
    pub fn push(&mut self, screen_rect: Rect) {
        self.position = None;
        if screen_rect.is_empty() || screen_rect.width <= 0.0 || screen_rect.height <= 0.0 {
            return;
        }
        if self.regions.first() == Some(&screen_rect) {
            return;
        }

        self.regions.insert(0, screen_rect);
        self.regions.truncate(self.capacity);
    }

    /// R (C# `Previous`): the next older area (the newest the first time), wrapping from the oldest back to
    /// the newest; `None` when no snip has been made yet.
    pub fn older(&mut self) -> Option<Rect> {
        let count = self.regions.len();
        if count == 0 {
            return None;
        }
        let at = self.position.map_or(0, |p| (p + 1) % count);
        self.position = Some(at);
        Some(self.regions[at])
    }

    /// Shift+R (C# `Next`): the next newer area (the oldest the first time), wrapping from the newest to
    /// the oldest; `None` when no snip has been made yet.
    pub fn newer(&mut self) -> Option<Rect> {
        let count = self.regions.len();
        if count == 0 {
            return None;
        }
        let at = match self.position {
            None | Some(0) => count - 1,
            Some(p) => p - 1,
        };
        self.position = Some(at);
        Some(self.regions[at])
    }

    /// A new capture: the next R gives the newest area again.
    pub fn reset(&mut self) {
        self.position = None;
    }

    pub fn clear(&mut self) {
        self.regions.clear();
        self.position = None;
    }

    /// A remembered area in overlay-local px for the virtual `screen`, kept on it: an area
    /// from a monitor that has since gone is moved back on, keeping its size where it fits,
    /// and one larger than the whole screen shrinks to it.
    pub fn fit_into(screen_rect: Rect, screen: PixelRect) -> Rect {
        let local = Rect::new(
            screen_rect.x - f64::from(screen.x),
            screen_rect.y - f64::from(screen.y),
            screen_rect.width,
            screen_rect.height,
        );
        clamp_into(
            local,
            Rect::new(0.0, 0.0, f64::from(screen.width), f64::from(screen.height)),
            1.0,
        )
    }
}

/// `r` moved, and shrunk where it is larger, to lie inside `bounds`, never below `min_size`
/// a side (C# `HandleGeometry.ClampInto`, kept private here).
fn clamp_into(r: Rect, bounds: Rect, min_size: f64) -> Rect {
    let w = r.width.clamp(min_size, min_size.max(bounds.width));
    let h = r.height.clamp(min_size, min_size.max(bounds.height));
    Rect::new(
        clamp_tolerant(r.x, bounds.left(), bounds.right() - w),
        clamp_tolerant(r.y, bounds.top(), bounds.bottom() - h),
        w,
        h,
    )
}

/// A clamp whose limits may cross: the minimum wins.
fn clamp_tolerant(value: f64, min: f64, max: f64) -> f64 {
    if max < min || value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    //! R / Shift+R: the areas of the last successful snips, newest first, kept for the app's
    //! lifetime. R steps back through them and Shift+R the other way, both wrapping around; a
    //! new capture starts again from the newest.

    use super::*;

    const A: Rect = Rect::new(10.0, 10.0, 100.0, 80.0);
    const B: Rect = Rect::new(200.0, 50.0, 300.0, 200.0);
    const C: Rect = Rect::new(-1500.0, 40.0, 640.0, 480.0); // on a monitor left of the primary

    fn with(oldest_first: &[Rect]) -> SnipRegionHistory {
        let mut history = SnipRegionHistory::default();
        for r in oldest_first {
            history.push(*r);
        }
        history
    }

    // ---------------------------------------------------------------- push ---

    #[test]
    fn push_puts_the_newest_first() {
        let history = with(&[A, B, C]);

        assert_eq!(&[C, B, A], history.regions());
        assert_eq!(Some(C), history.latest());
    }

    #[test]
    fn push_collapses_a_repeat_of_the_newest() {
        let history = with(&[A, B, B]);

        assert_eq!(&[B, A], history.regions());
    }

    #[test]
    fn push_keeps_an_older_duplicate_only_consecutive_ones_collapse() {
        let history = with(&[A, B, A]);

        assert_eq!(&[A, B, A], history.regions());
    }

    #[test]
    fn push_keeps_at_most_eight_dropping_the_oldest() {
        let mut history = SnipRegionHistory::default();
        for i in 0..10 {
            history.push(Rect::new(f64::from(i), 0.0, 50.0, 50.0));
        }

        assert_eq!(SnipRegionHistory::DEFAULT_CAPACITY, history.len());
        assert_eq!(8, history.len());
        assert_eq!(Rect::new(9.0, 0.0, 50.0, 50.0), history.regions()[0]);
        assert_eq!(
            Some(&Rect::new(2.0, 0.0, 50.0, 50.0)),
            history.regions().last()
        );
    }

    #[test]
    fn push_ignores_an_area_with_no_size() {
        for (width, height) in [(0.0, 0.0), (0.0, 40.0), (40.0, 0.0)] {
            let mut history = with(&[A]);

            history.push(Rect::new(5.0, 5.0, width, height));

            assert_eq!(&[A], history.regions(), "{width}x{height}");
        }
    }

    #[test]
    fn push_ignores_an_empty_rect() {
        let mut history = with(&[A]);

        history.push(Rect::EMPTY);

        assert_eq!(&[A], history.regions());
    }

    // ---------------------------------------------------------------- R / Shift+R ---

    #[test]
    fn older_starts_at_the_last_snip_then_steps_back_through_older_ones() {
        let mut history = with(&[A, B, C]);

        assert_eq!(Some(C), history.older());
        assert_eq!(Some(B), history.older());
        assert_eq!(Some(A), history.older());
    }

    #[test]
    fn older_wraps_from_the_oldest_back_to_the_newest() {
        let mut history = with(&[A, B]);
        history.older();
        history.older();

        assert_eq!(Some(B), history.older());
    }

    #[test]
    fn newer_at_the_start_goes_the_other_way_to_the_oldest() {
        let mut history = with(&[A, B, C]);

        assert_eq!(Some(A), history.newer());
        assert_eq!(Some(B), history.newer());
        assert_eq!(Some(C), history.newer());
    }

    #[test]
    fn newer_after_older_steps_back_towards_the_newest() {
        let mut history = with(&[A, B, C]);
        history.older(); // C
        history.older(); // B

        assert_eq!(Some(C), history.newer());
    }

    #[test]
    fn newer_wraps_from_the_newest_to_the_oldest() {
        let mut history = with(&[A, B, C]);
        history.older(); // C, the newest

        assert_eq!(Some(A), history.newer());
    }

    #[test]
    fn older_and_newer_with_no_snips_yet_give_nothing() {
        let mut history = SnipRegionHistory::default();

        assert_eq!(None, history.older());
        assert_eq!(None, history.newer());
        assert_eq!(None, history.latest());
    }

    #[test]
    fn reset_starts_over_at_the_newest() {
        let mut history = with(&[A, B, C]);
        history.older();
        history.older();

        history.reset();

        assert_eq!(Some(C), history.older());
    }

    #[test]
    fn push_starts_over_at_the_newest() {
        let mut history = with(&[A, B]);
        history.older();
        history.older();

        history.push(C);

        assert_eq!(Some(C), history.older());
    }

    #[test]
    fn clear_forgets_every_area() {
        let mut history = with(&[A, B]);

        history.clear();

        assert_eq!(0, history.len());
        assert_eq!(None, history.older());
    }

    // ---------------------------------------------------------------- fitting ---

    #[test]
    fn fit_into_maps_screen_pixels_to_the_overlay() {
        let screen = PixelRect::new(-1920, 0, 3840, 1080);

        let local = SnipRegionHistory::fit_into(C, screen);

        assert_eq!(Rect::new(420.0, 40.0, 640.0, 480.0), local);
    }

    #[test]
    fn fit_into_moves_an_area_from_a_monitor_that_is_gone_back_on_screen_keeping_its_size() {
        let screen = PixelRect::new(0, 0, 1920, 1080);
        let on_a_missing_monitor = Rect::new(2500.0, 900.0, 400.0, 300.0);

        let local = SnipRegionHistory::fit_into(on_a_missing_monitor, screen);

        assert_eq!(Rect::new(1520.0, 780.0, 400.0, 300.0), local);
    }

    #[test]
    fn fit_into_shrinks_an_area_larger_than_the_smaller_screen() {
        let screen = PixelRect::new(0, 0, 1280, 720);
        let both_monitors = Rect::new(0.0, 0.0, 3840.0, 1080.0);

        let local = SnipRegionHistory::fit_into(both_monitors, screen);

        assert_eq!(Rect::new(0.0, 0.0, 1280.0, 720.0), local);
    }

    #[test]
    fn fit_into_leaves_an_area_that_fits_alone() {
        let screen = PixelRect::new(0, 0, 1920, 1080);

        assert_eq!(B, SnipRegionHistory::fit_into(B, screen));
    }
}
