//! The number-marker tool's counter (C# `NumberSequence.cs`): the number the next click
//! places. Each placement moves it on by one, + and - change it by hand (never below
//! [`NumberSequence::FIRST`]), and undoing or redoing a marker moves it back or on again,
//! unless it was changed by hand since, which keeps the number the user chose. Immutable:
//! the window keeps the current value and swaps it for the result.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NumberSequence {
    next: i32,
}

impl Default for NumberSequence {
    fn default() -> Self {
        Self::START
    }
}

impl NumberSequence {
    pub const FIRST: i32 = 1;
    /// The largest number a marker shows; three digits still fit its circle.
    pub const LAST: i32 = 999;

    pub const START: NumberSequence = NumberSequence { next: Self::FIRST };

    pub fn new(next: i32) -> NumberSequence {
        NumberSequence {
            next: next.clamp(Self::FIRST, Self::LAST),
        }
    }

    /// The number the next marker gets.
    pub fn next(self) -> i32 {
        self.next
    }

    /// A marker with [`NumberSequence::next`] was placed: the one after it is next.
    pub fn after_placing(self) -> NumberSequence {
        NumberSequence::new(self.next + 1)
    }

    /// + (positive) or - (negative): change the next number by `delta`.
    pub fn adjusted(self, delta: i32) -> NumberSequence {
        let next = (i64::from(self.next) + i64::from(delta))
            .clamp(i64::from(Self::FIRST), i64::from(Self::LAST));
        // In range after the clamp, so the conversion always succeeds.
        NumberSequence::new(i32::try_from(next).unwrap_or(Self::LAST))
    }

    /// The marker numbered `placed` was undone: it is next again, if the counter still
    /// follows it.
    pub fn after_undoing(self, placed: i32) -> NumberSequence {
        if i64::from(self.next) == i64::from(placed) + 1 {
            NumberSequence::new(placed)
        } else {
            self
        }
    }

    /// The marker numbered `placed` was redone: the counter moves past it again, if it still
    /// stands at it.
    pub fn after_redoing(self, placed: i32) -> NumberSequence {
        if self.next == placed {
            NumberSequence::new(placed.saturating_add(1))
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from NumberSequenceTests.cs.

    // ------------------------------------------------------------ placing ---

    #[test]
    fn start_places_one_first() {
        assert_eq!(NumberSequence::START.next(), 1);
    }

    #[test]
    fn after_placing_the_next_number_is_one_higher() {
        let sequence = NumberSequence::START.after_placing().after_placing();

        assert_eq!(sequence.next(), 3);
    }

    #[test]
    fn after_placing_leaves_the_earlier_sequence_alone() {
        let before = NumberSequence::new(4);

        let after = before.after_placing();

        assert_eq!(before.next(), 4);
        assert_eq!(after.next(), 5);
    }

    // ------------------------------------------------------------ + and - ---

    #[test]
    fn adjusted_changes_the_next_number() {
        for (next, delta, expected) in [(5, 1, 6), (5, -1, 4), (5, 3, 8), (2, -1, 1)] {
            assert_eq!(NumberSequence::new(next).adjusted(delta).next(), expected);
        }
    }

    #[test]
    fn adjusted_never_goes_below_one() {
        for (next, delta) in [(1, -1), (3, -10)] {
            assert_eq!(
                NumberSequence::new(next).adjusted(delta).next(),
                NumberSequence::FIRST
            );
        }
    }

    #[test]
    fn adjusted_then_placing_continues_from_the_adjusted_number() {
        let sequence = NumberSequence::START.adjusted(4);

        assert_eq!(sequence.next(), 5);
        assert_eq!(sequence.after_placing().next(), 6);
    }

    #[test]
    fn adjusted_by_a_huge_delta_stays_in_range() {
        let sequence = NumberSequence::new(5);

        assert_eq!(sequence.adjusted(i32::MAX).next(), NumberSequence::LAST);
        assert_eq!(sequence.adjusted(i32::MIN).next(), NumberSequence::FIRST);
    }

    // ------------------------------------------------------------ range ---

    #[test]
    fn constructor_clamps_up_to_one() {
        for next in [0, -7] {
            assert_eq!(NumberSequence::new(next).next(), NumberSequence::FIRST);
        }
    }

    #[test]
    fn constructor_clamps_down_to_the_largest_number_a_marker_shows() {
        assert_eq!(
            NumberSequence::new(NumberSequence::LAST + 50).next(),
            NumberSequence::LAST
        );
    }

    #[test]
    fn after_placing_the_last_stays_at_the_last() {
        assert_eq!(
            NumberSequence::new(NumberSequence::LAST)
                .after_placing()
                .next(),
            NumberSequence::LAST
        );
    }

    // ------------------------------------------------------------ undo / redo ---

    #[test]
    fn after_undoing_the_last_marker_places_its_number_again() {
        // Arrange: 1, 2 and 3 placed, so 4 is next.
        let sequence = NumberSequence::START
            .after_placing()
            .after_placing()
            .after_placing();

        // Act
        let undone = sequence.after_undoing(3);

        // Assert
        assert_eq!(undone.next(), 3);
    }

    #[test]
    fn after_undoing_every_marker_counts_back_to_one() {
        let sequence = NumberSequence::START.after_placing().after_placing();

        let undone = sequence.after_undoing(2).after_undoing(1);

        assert_eq!(undone.next(), 1);
    }

    #[test]
    fn after_undoing_keeps_a_number_chosen_by_hand_since() {
        // 1 placed, then + pressed up to 5: undoing marker 1 must not throw the 5 away.
        let sequence = NumberSequence::START.after_placing().adjusted(3);

        let undone = sequence.after_undoing(1);

        assert_eq!(undone.next(), 5);
    }

    #[test]
    fn after_redoing_moves_on_past_the_restored_marker() {
        let undone = NumberSequence::START
            .after_placing()
            .after_placing()
            .after_undoing(2)
            .after_undoing(1);

        let redone = undone.after_redoing(1).after_redoing(2);

        assert_eq!(redone.next(), 3);
    }

    #[test]
    fn after_redoing_keeps_a_number_chosen_by_hand_since() {
        let sequence = NumberSequence::START
            .after_placing()
            .after_undoing(1)
            .adjusted(6);

        let redone = sequence.after_redoing(1);

        assert_eq!(redone.next(), 7);
    }

    #[test]
    fn sequences_with_the_same_next_number_are_equal() {
        assert_eq!(
            NumberSequence::new(3),
            NumberSequence::START.after_placing().after_placing()
        );
    }
}
