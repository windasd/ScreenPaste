//! Port of `src/ScreenPaste/Capture/SnipRecordStore.cs`.

use std::sync::Arc;

use crate::geom::PixelRect;
use crate::image::BgraImage;
use crate::rendering::cursor_alpha::CursorSnapshot;

/// The snip history that , / . replay: the last successful snips, newest first, in memory
/// only. It holds at most [`capacity`](Self::capacity) records and
/// [`budget_bytes`](Self::budget_bytes) bytes between them, dropping the oldest first. A
/// position walks it: the live screen of the capture in progress (`None`), or the index of
/// the record shown (0 the newest). Generic so the bookkeeping is tested without bitmaps; the
/// app stores [`SnipRecord`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct SnipRecordStore<T> {
    /// Newest first, each with its size in bytes.
    records: Vec<(T, i64)>,
    capacity: usize,
    budget_bytes: i64,
    total_bytes: i64,
    position: Option<usize>,
}

impl<T> SnipRecordStore<T> {
    /// A store of at most `capacity` records and `budget_bytes` bytes; negative bounds are 0
    /// (the history is off).
    pub fn new(capacity: i32, budget_bytes: i64) -> Self {
        Self {
            records: Vec::new(),
            capacity: usize::try_from(capacity).unwrap_or(0),
            budget_bytes: budget_bytes.max(0),
            total_bytes: 0,
            position: None,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn budget_bytes(&self) -> i64 {
        self.budget_bytes
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn total_bytes(&self) -> i64 {
        self.total_bytes
    }

    /// Newest first.
    pub fn items(&self) -> impl Iterator<Item = &T> {
        self.records.iter().map(|(record, _)| record)
    }

    /// `None` on the live screen, else the index of the record shown.
    pub fn position(&self) -> Option<usize> {
        self.position
    }

    pub fn is_live(&self) -> bool {
        self.position.is_none()
    }

    /// The record shown, or `None` on the live screen.
    pub fn current(&self) -> Option<&T> {
        self.position
            .and_then(|p| self.records.get(p))
            .map(|(record, _)| record)
    }

    /// Remember a snip of `bytes`, dropping the oldest records until the count and the budget
    /// allow it. One larger than the whole budget is turned away and the others are kept.
    /// Either way the position goes back to the live screen.
    pub fn add(&mut self, record: T, bytes: i64) -> bool {
        self.position = None;
        if !self.accepts(bytes) {
            return false;
        }

        self.records.insert(0, (record, bytes));
        self.total_bytes += bytes;
        while self.records.len() > self.capacity || self.total_bytes > self.budget_bytes {
            if let Some((_, dropped)) = self.records.pop() {
                self.total_bytes -= dropped;
            }
        }
        true
    }

    /// Whether [`add`](Self::add) would keep a record of `bytes` (dropping older ones to make
    /// room), so a caller can skip building one that would be turned away: none while the
    /// history is off, nor one larger than the whole budget.
    pub fn accepts(&self, bytes: i64) -> bool {
        self.capacity > 0 && bytes >= 0 && bytes <= self.budget_bytes
    }

    /// ',': show the next older record (the newest, from the live screen). False at the
    /// oldest, or with no records at all.
    pub fn move_older(&mut self) -> bool {
        let next = self.position.map_or(0, |p| p + 1);
        if next >= self.records.len() {
            return false;
        }
        self.position = Some(next);
        true
    }

    /// '.': show the next newer record; past the newest, the live screen again. False when
    /// already on the live screen.
    pub fn move_newer(&mut self) -> bool {
        match self.position {
            None => false,
            Some(p) => {
                self.position = p.checked_sub(1);
                true
            }
        }
    }

    /// A new capture starts on its own live screen.
    pub fn reset(&mut self) {
        self.position = None;
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.total_bytes = 0;
        self.position = None;
    }

    /// Drop every record `matches` picks (one of another screen layout, which the overlay
    /// cannot show); the position goes back to the live screen. Gives how many went.
    pub fn remove_all(&mut self, mut matches: impl FnMut(&T) -> bool) -> usize {
        let before = self.records.len();
        let mut freed = 0;
        self.records.retain(|(record, bytes)| {
            let drop = matches(record);
            if drop {
                freed += bytes;
            }
            !drop
        });
        self.total_bytes -= freed;
        self.position = None;
        before - self.records.len()
    }
}

/// One successful snip, as , / . bring it back: the screenshot it was cut from, the screen
/// layout (the virtual screen's bounds) and area, the area flattened with its annotations
/// (and without the pointer, which `cursor` keeps apart).
#[derive(Debug, Clone, PartialEq)]
pub struct SnipRecord {
    pub screenshot: Arc<BgraImage>,
    pub screen: PixelRect,
    pub region: PixelRect,
    pub annotated: Arc<BgraImage>,
    pub cursor: Option<CursorSnapshot>,
}

impl SnipRecord {
    /// What it holds in memory: 32 bits a pixel, for both bitmaps.
    pub fn bytes(&self) -> i64 {
        Self::bytes_of(
            i64::from(self.screenshot.width()),
            i64::from(self.screenshot.height()),
        ) + Self::bytes_of(
            i64::from(self.annotated.width()),
            i64::from(self.annotated.height()),
        )
    }

    pub fn bytes_of(width: i64, height: i64) -> i64 {
        width.max(0) * height.max(0) * 4
    }
}

/// The snip history's bounds: the settings may lower Snipaste's 8 records and the 512 MB
/// budget, but never raise them (C# `SnipHistoryLimits`).
pub const MAX_SNIP_RECORDS: i32 = 8;
pub const MAX_SNIP_BUDGET_MB: i32 = 512;
const BYTES_PER_MB: i64 = 1024 * 1024;

/// `AppSettings::snip_history_count`, within 0 (history off) to 8.
pub fn snip_history_capacity(setting: i32) -> i32 {
    setting.clamp(0, MAX_SNIP_RECORDS)
}

/// `AppSettings::snip_history_budget_mb` in bytes, within 0 to 512 MB.
pub fn snip_history_budget_bytes(megabytes: i32) -> i64 {
    i64::from(megabytes.clamp(0, MAX_SNIP_BUDGET_MB)) * BYTES_PER_MB
}

#[cfg(test)]
mod tests {
    //! , / . replay the snip history: the last successful snips, newest first, held in memory
    //! up to a record count and a byte budget, oldest dropped first. The records here are
    //! plain strings with a made-up size; the store never looks inside them.

    use super::*;

    const MB: i64 = 1024 * 1024;

    fn store(capacity: i32, budget: i64) -> SnipRecordStore<&'static str> {
        SnipRecordStore::new(capacity, budget)
    }

    fn default_store() -> SnipRecordStore<&'static str> {
        store(8, 512 * MB)
    }

    fn with(oldest_first: &[&'static str]) -> SnipRecordStore<&'static str> {
        let mut store = default_store();
        for r in oldest_first {
            store.add(*r, 10 * MB);
        }
        store
    }

    fn items(store: &SnipRecordStore<&'static str>) -> Vec<&'static str> {
        store.items().copied().collect()
    }

    // ---------------------------------------------------------------- adding, eviction ---

    #[test]
    fn add_puts_the_newest_first_and_counts_its_bytes() {
        let mut store = default_store();

        store.add("a", 10 * MB);
        store.add("b", 20 * MB);

        assert_eq!(vec!["b", "a"], items(&store));
        assert_eq!(30 * MB, store.total_bytes());
    }

    #[test]
    fn add_past_the_record_count_drops_the_oldest() {
        let mut store = store(3, 512 * MB);

        for r in ["a", "b", "c", "d"] {
            store.add(r, MB);
        }

        assert_eq!(vec!["d", "c", "b"], items(&store));
        assert_eq!(3 * MB, store.total_bytes());
    }

    #[test]
    fn add_past_the_byte_budget_drops_the_oldest_until_it_fits() {
        let mut store = store(8, 100 * MB);
        store.add("a", 40 * MB);
        store.add("b", 30 * MB);
        store.add("c", 20 * MB);

        store.add("d", 60 * MB); // 150 MB: a and b have to go

        assert_eq!(vec!["d", "c"], items(&store));
        assert_eq!(80 * MB, store.total_bytes());
    }

    #[test]
    fn add_exactly_the_budget_fits() {
        let mut store = store(8, 100 * MB);

        assert!(store.add("a", 100 * MB));
        assert_eq!(1, store.len());
    }

    #[test]
    fn add_a_record_larger_than_the_whole_budget_is_turned_away_leaving_the_others() {
        let mut store = store(8, 100 * MB);
        store.add("a", 40 * MB);

        let added = store.add("huge", 101 * MB);

        assert!(!added);
        assert_eq!(vec!["a"], items(&store));
        assert_eq!(40 * MB, store.total_bytes());
    }

    #[test]
    fn add_with_no_room_at_all_keeps_nothing() {
        let mut store = store(0, 512 * MB);

        assert!(!store.add("a", MB));
        assert_eq!(0, store.len());
    }

    #[test]
    fn add_a_negative_size_is_turned_away() {
        let mut store = default_store();

        assert!(!store.add("a", -1));
        assert_eq!(0, store.len());
    }

    #[test]
    fn accepts_tells_beforehand_whether_add_would_keep_a_record_of_that_size() {
        for (capacity, budget, bytes, expected) in [
            (8, 100, 100, true), // exactly the budget
            (8, 100, 0, true),
            (8, 100, 101, false), // larger than the whole budget
            (8, 100, -1, false),
            (0, 100, 1, false), // history off
            (8, 0, 1, false),   // no budget
        ] {
            let mut store = store(capacity, budget);

            assert_eq!(
                expected,
                store.accepts(bytes),
                "{capacity}, {budget}, {bytes}"
            );
            assert_eq!(
                expected,
                store.add("a", bytes),
                "{capacity}, {budget}, {bytes}"
            );
        }
    }

    #[test]
    fn accepts_does_not_depend_on_what_is_already_held() {
        // The oldest records make room, so a full store still takes one within the budget.
        let mut store = store(2, 30);
        store.add("a", 20);
        store.add("b", 10);

        assert!(store.accepts(30));
        assert_eq!(vec!["b", "a"], items(&store));
        assert_eq!(None, store.position());
    }

    // ---------------------------------------------------------------- , and . ---

    #[test]
    fn store_starts_on_the_live_screen_with_no_record_shown() {
        let store = with(&["a", "b"]);

        assert!(store.is_live());
        assert_eq!(None, store.position());
        assert_eq!(None, store.current());
    }

    #[test]
    fn move_older_from_the_live_screen_shows_the_last_snip_then_older_ones() {
        let mut store = with(&["a", "b", "c"]);

        assert!(store.move_older());
        assert_eq!(Some(&"c"), store.current());
        assert!(store.move_older());
        assert_eq!(Some(&"b"), store.current());
    }

    #[test]
    fn move_older_stops_at_the_oldest() {
        let mut store = with(&["a", "b"]);
        store.move_older();
        store.move_older();

        assert!(!store.move_older());
        assert_eq!(Some(&"a"), store.current());
    }

    #[test]
    fn move_newer_steps_back_and_past_the_newest_returns_to_the_live_screen() {
        let mut store = with(&["a", "b", "c"]);
        store.move_older();
        store.move_older(); // b

        assert!(store.move_newer());
        assert_eq!(Some(&"c"), store.current());
        assert!(store.move_newer());
        assert!(store.is_live());
        assert_eq!(None, store.current());
    }

    #[test]
    fn move_newer_on_the_live_screen_goes_nowhere() {
        let mut store = with(&["a"]);

        assert!(!store.move_newer());
        assert!(store.is_live());
    }

    #[test]
    fn move_older_with_no_records_goes_nowhere() {
        let mut store = default_store();

        assert!(!store.move_older());
        assert!(store.is_live());
    }

    #[test]
    fn add_returns_to_the_live_screen() {
        let mut store = with(&["a", "b"]);
        store.move_older();

        store.add("c", MB);

        assert!(store.is_live());
    }

    #[test]
    fn reset_returns_to_the_live_screen_keeping_the_records() {
        let mut store = with(&["a", "b"]);
        store.move_older();

        store.reset();

        assert!(store.is_live());
        assert_eq!(2, store.len());
    }

    #[test]
    fn clear_drops_every_record_and_its_bytes() {
        let mut store = with(&["a", "b"]);
        store.move_older();

        store.clear();

        assert_eq!(0, store.len());
        assert_eq!(0, store.total_bytes());
        assert!(store.is_live());
    }

    #[test]
    fn remove_all_drops_the_matching_records_and_their_bytes() {
        let mut store = default_store();
        store.add("keep-1", 10 * MB);
        store.add("drop", 30 * MB);
        store.add("keep-2", 20 * MB);
        store.move_older();

        let removed = store.remove_all(|r| *r == "drop");

        assert_eq!(1, removed);
        assert_eq!(vec!["keep-2", "keep-1"], items(&store));
        assert_eq!(30 * MB, store.total_bytes());
        assert!(store.is_live());
    }

    // ---------------------------------------------------------------- limits ---

    #[test]
    fn limits_record_count_is_the_setting_capped_at_eight() {
        for (setting, expected) in [
            (8, 8),
            (3, 3),
            (20, 8), // never more than Snipaste's 8
            (0, 0),  // 0 turns the history off
            (-4, 0),
        ] {
            assert_eq!(
                expected,
                snip_history_capacity(setting),
                "setting {setting}"
            );
        }
    }

    #[test]
    fn limits_budget_is_the_setting_in_megabytes_capped_at_512() {
        for (setting, expected_mb) in [(512, 512), (100, 100), (4096, 512), (-1, 0)] {
            assert_eq!(
                expected_mb * MB,
                snip_history_budget_bytes(setting),
                "setting {setting}"
            );
        }
    }

    #[test]
    fn record_bytes_count_the_screenshot_and_the_flattened_area() {
        // Arrange
        let record = SnipRecord {
            screenshot: Arc::new(BgraImage::new(40, 30)),
            screen: PixelRect::new(0, 0, 40, 30),
            region: PixelRect::new(5, 5, 10, 8),
            annotated: Arc::new(BgraImage::new(10, 8)),
            cursor: None,
        };

        // Act + Assert
        assert_eq!(40 * 30 * 4 + 10 * 8 * 4, record.bytes());
    }

    #[test]
    fn record_size_is_four_bytes_a_pixel_without_overflowing_on_huge_screens() {
        assert_eq!(1920 * 1080 * 4, SnipRecord::bytes_of(1920, 1080));
        assert_eq!(40000 * 40000 * 4, SnipRecord::bytes_of(40000, 40000));
        assert_eq!(0, SnipRecord::bytes_of(0, 1080));
    }
}
