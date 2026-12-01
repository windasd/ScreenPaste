//! Detects a modifier "tap" (C# `Input/ModifierTapTracker.cs`).

use super::key::{Key, ModifierKeys};

/// Detects a modifier "tap": Shift (or Alt, Ctrl, Win) pressed and released with no other
/// key, mouse button or wheel event in between. A plain key-down handler cannot tell a tap
/// from the start of Shift+R or a Shift+drag, which is why the loupe's Shift colour toggle
/// used to flip whenever a Shift chord was used.
///
/// Feed it the effective key ([`super::key_input_normalizer`]) and the keyboard modifiers as
/// they are after the event; the window reports mouse activity through
/// [`ModifierTapTracker::cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModifierTapTracker {
    armed: ModifierKeys,
}

impl ModifierTapTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// `key`: the effective key that went down. `modifiers`: the keyboard modifiers including
    /// this press. `mouse_button_down`: a mouse button is held (a drag is in progress).
    pub fn key_down(&mut self, key: Key, modifiers: ModifierKeys, mouse_button_down: bool) {
        let modifier = key.modifier_flag();
        if !modifier.is_empty() && modifier == self.armed {
            return; // auto-repeat while held
        }

        // Arm only when this modifier is the only one held, so Shift pressed under an
        // already-held Ctrl (even one this tracker never saw go down) is no tap.
        self.armed = if !modifier.is_empty() && modifiers == modifier && !mouse_button_down {
            modifier
        } else {
            ModifierKeys::NONE
        };
    }

    /// Returns the modifier that was tapped, or NONE. Any other key-up in between ends the tap.
    pub fn key_up(&mut self, key: Key) -> ModifierKeys {
        let modifier = key.modifier_flag();
        let tapped = if !modifier.is_empty() && modifier == self.armed {
            modifier
        } else {
            ModifierKeys::NONE
        };
        self.armed = ModifierKeys::NONE;
        tapped
    }

    /// A mouse button, the wheel or a focus change came in between: no tap.
    pub fn cancel(&mut self) {
        self.armed = ModifierKeys::NONE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
    const ALT: ModifierKeys = ModifierKeys::ALT;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;

    #[test]
    fn shift_down_then_up_is_a_shift_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false);
        let tapped = taps.key_up(Key::LeftShift);

        assert_eq!(tapped, SHIFT);
    }

    #[test]
    fn right_shift_counts_as_a_shift_tap_too() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::RightShift, SHIFT, false);

        assert_eq!(taps.key_up(Key::RightShift), SHIFT);
    }

    #[test]
    fn auto_repeat_while_held_still_ends_in_a_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.key_down(Key::LeftShift, SHIFT, false);

        assert_eq!(taps.key_up(Key::LeftShift), SHIFT);
    }

    #[test]
    fn shift_r_is_not_a_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.key_down(Key::R, SHIFT, false);
        taps.key_up(Key::R);
        let tapped = taps.key_up(Key::LeftShift);

        assert_eq!(tapped, NONE);
    }

    #[test]
    fn another_key_released_while_shift_is_held_cancels_the_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false); // R was already held before Shift went down
        taps.key_up(Key::R);

        assert_eq!(taps.key_up(Key::LeftShift), NONE);
    }

    #[test]
    fn a_mouse_button_or_wheel_in_between_cancels_the_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.cancel(); // the window reports a mouse button or wheel event

        assert_eq!(taps.key_up(Key::LeftShift), NONE);
    }

    #[test]
    fn shift_pressed_during_a_drag_is_not_a_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, true); // Shift+drag snapping

        assert_eq!(taps.key_up(Key::LeftShift), NONE);
    }

    #[test]
    fn alt_c_is_not_an_alt_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftAlt, ALT, false);
        taps.key_down(Key::C, ALT, false);
        taps.key_up(Key::C);
        let tapped = taps.key_up(Key::LeftAlt);

        assert_eq!(tapped, NONE);
    }

    #[test]
    fn alt_down_then_up_is_an_alt_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::RightAlt, ALT, false);

        assert_eq!(taps.key_up(Key::RightAlt), ALT);
    }

    #[test]
    fn shift_pressed_while_ctrl_is_held_is_not_a_tap() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftCtrl, CTRL, false);
        taps.key_down(Key::LeftShift, CTRL | SHIFT, false);
        let shift_tap = taps.key_up(Key::LeftShift);
        let ctrl_tap = taps.key_up(Key::LeftCtrl);

        assert_eq!(shift_tap, NONE);
        assert_eq!(ctrl_tap, NONE);
    }

    #[test]
    fn shift_pressed_while_an_unseen_ctrl_is_held_is_not_a_tap() {
        let mut taps = ModifierTapTracker::new();

        // Ctrl went down before the overlay had focus, so only the modifier state shows it.
        taps.key_down(Key::LeftShift, CTRL | SHIFT, false);

        assert_eq!(taps.key_up(Key::LeftShift), NONE);
    }

    #[test]
    fn a_tap_fires_once() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.key_up(Key::LeftShift);

        assert_eq!(taps.key_up(Key::LeftShift), NONE);
    }

    #[test]
    fn an_ordinary_key_never_taps() {
        let mut taps = ModifierTapTracker::new();

        taps.key_down(Key::C, NONE, false);

        assert_eq!(taps.key_up(Key::C), NONE);
    }

    #[test]
    fn a_cancelled_tap_does_not_block_the_next_one() {
        let mut taps = ModifierTapTracker::new();
        taps.key_down(Key::LeftShift, SHIFT, false);
        taps.cancel();
        taps.key_up(Key::LeftShift);

        taps.key_down(Key::LeftShift, SHIFT, false);
        let tapped = taps.key_up(Key::LeftShift);

        assert_eq!(tapped, SHIFT);
    }
}
