//! Port of `src/ScreenPaste/Output/ClosedPinHistory.cs`.

/// How a pin goes away (Snipaste's close-versus-destroy model).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinCloseKind {
    /// Esc, Ctrl+W, a double-click, the menu's Close: the paste hotkey can bring it back.
    Recoverable,
    /// Shift+Esc or the menu's Destroy: gone for good.
    Destroy,
}

/// The pins closed recoverably, newest first, so the paste hotkey can bring the last one
/// back. It holds at most [`capacity`](Self::capacity) of them (0 turns it off) and drops the
/// oldest first; a destroyed pin is never kept. In memory only. Generic so the bookkeeping is
/// tested without windows or bitmaps; PinManager keeps [`ClosedPin`]s.
///
/// [`ClosedPin`]: crate::output::pin_content::ClosedPin
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedPinHistory<T> {
    /// Newest first.
    items: Vec<T>,
    capacity: usize,
}

impl<T> ClosedPinHistory<T> {
    /// A history keeping at most `capacity` pins; a negative capacity turns it off.
    pub fn new(capacity: i32) -> Self {
        Self {
            items: Vec::new(),
            capacity: clamp_capacity(capacity),
        }
    }

    /// How many closed pins are kept.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Change how many closed pins are kept. Lowering it drops the oldest at once.
    pub fn set_capacity(&mut self, capacity: i32) {
        self.capacity = clamp_capacity(capacity);
        self.trim();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Newest first.
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Remember a pin closed as `kind`; the oldest goes when the history is full. False when
    /// it was not kept: destroyed, or the history is off.
    pub fn add(&mut self, item: T, kind: PinCloseKind) -> bool {
        if kind == PinCloseKind::Destroy || self.capacity == 0 {
            return false;
        }
        self.items.insert(0, item);
        self.trim();
        true
    }

    /// Take the newest closed pin out, to open it again; `None` when there is none.
    pub fn pop(&mut self) -> Option<T> {
        (!self.items.is_empty()).then(|| self.items.remove(0))
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    fn trim(&mut self) {
        self.items.truncate(self.capacity);
    }
}

fn clamp_capacity(capacity: i32) -> usize {
    usize::try_from(capacity).unwrap_or(0)
}

/// The closed-pin history's bounds: each kept pin holds its whole image, so the setting is
/// capped (C# `ClosedPinLimits.MaxPins`).
pub const MAX_CLOSED_PINS: i32 = 16;

/// `AppSettings::max_recoverable_closed_pins`, within 0 (history off) to
/// [`MAX_CLOSED_PINS`] (C# `ClosedPinLimits.Capacity`).
pub fn closed_pin_capacity(setting: i32) -> i32 {
    setting.clamp(0, MAX_CLOSED_PINS)
}

#[cfg(test)]
mod tests {
    //! Snipaste's close-versus-destroy model: a pin closed with Esc, Ctrl+W or a double-click
    //! is remembered so the paste hotkey can bring it back, newest first, up to a capacity (0
    //! turns it off); one destroyed with Shift+Esc never is. The entries here are plain
    //! strings; the history never looks inside them.

    use super::*;

    fn with(capacity: i32, oldest_first: &[&'static str]) -> ClosedPinHistory<&'static str> {
        let mut history = ClosedPinHistory::new(capacity);
        for pin in oldest_first {
            history.add(*pin, PinCloseKind::Recoverable);
        }
        history
    }

    // ---------------------------------------------------------------- adding ---

    #[test]
    fn add_puts_the_newest_first() {
        let mut history = ClosedPinHistory::new(3);

        history.add("a", PinCloseKind::Recoverable);
        history.add("b", PinCloseKind::Recoverable);

        assert_eq!(&["b", "a"], history.items());
        assert_eq!(2, history.len());
    }

    #[test]
    fn add_past_the_capacity_drops_the_oldest() {
        let history = with(2, &["a", "b", "c"]);

        assert_eq!(&["c", "b"], history.items());
    }

    #[test]
    fn add_with_capacity_one_keeps_only_the_last_closed() {
        let history = with(1, &["a", "b"]);

        assert_eq!(&["b"], history.items());
    }

    #[test]
    fn add_with_capacity_zero_keeps_nothing() {
        let mut history = ClosedPinHistory::new(0);

        let kept = history.add("a", PinCloseKind::Recoverable);

        assert!(!kept);
        assert_eq!(0, history.len());
    }

    #[test]
    fn add_a_destroyed_pin_bypasses_the_history() {
        let mut history = with(3, &["a"]);

        let kept = history.add("b", PinCloseKind::Destroy);

        assert!(!kept);
        assert_eq!(&["a"], history.items());
    }

    #[test]
    fn add_a_recoverable_pin_says_it_was_kept() {
        let mut history = ClosedPinHistory::new(1);

        assert!(history.add("a", PinCloseKind::Recoverable));
    }

    #[test]
    fn negative_capacity_turns_the_history_off() {
        let mut history = ClosedPinHistory::new(-2);

        history.add("a", PinCloseKind::Recoverable);

        assert_eq!(0, history.capacity());
        assert_eq!(0, history.len());
    }

    // ---------------------------------------------------------------- restoring ---

    #[test]
    fn pop_takes_the_newest_first() {
        let mut history = with(3, &["a", "b", "c"]);

        assert_eq!(Some("c"), history.pop());
        assert_eq!(Some("b"), history.pop());
        assert_eq!(&["a"], history.items());
    }

    #[test]
    fn pop_when_empty_gives_none() {
        let mut history: ClosedPinHistory<&str> = ClosedPinHistory::new(3);

        assert_eq!(None, history.pop());
    }

    #[test]
    fn pop_after_the_last_gives_none() {
        let mut history = with(3, &["a"]);

        history.pop();

        assert_eq!(None, history.pop());
    }

    // ---------------------------------------------------------------- capacity at runtime ---

    #[test]
    fn lowering_the_capacity_drops_the_oldest() {
        let mut history = with(5, &["a", "b", "c", "d"]);

        history.set_capacity(2);

        assert_eq!(&["d", "c"], history.items());
    }

    #[test]
    fn lowering_the_capacity_to_zero_forgets_everything() {
        let mut history = with(5, &["a", "b"]);

        history.set_capacity(0);

        assert_eq!(0, history.len());
    }

    #[test]
    fn raising_the_capacity_keeps_what_is_there_and_makes_room() {
        let mut history = with(1, &["a"]);

        history.set_capacity(3);
        history.add("b", PinCloseKind::Recoverable);

        assert_eq!(&["b", "a"], history.items());
    }

    // ---------------------------------------------------------------- clearing ---

    #[test]
    fn clear_forgets_everything_and_keeps_the_capacity() {
        let mut history = with(3, &["a", "b"]);

        history.clear();

        assert_eq!(0, history.len());
        assert_eq!(3, history.capacity());
    }

    // ---------------------------------------------------------------- the setting ---

    #[test]
    fn capacity_from_the_setting_is_kept_within_its_bounds() {
        for (setting, expected) in [(1, 1), (0, 0), (-3, 0), (5, 5), (1000, MAX_CLOSED_PINS)] {
            assert_eq!(expected, closed_pin_capacity(setting), "setting {setting}");
        }
    }
}
