//! Picks the rect to highlight from the detected candidates under the cursor
//! (C# `Capture/DetectionChooser.cs`; the UI Automation detection itself is the platform's).

use crate::geom::Rect;

/// What hovering highlights while framing: the UI element under the cursor (walked outward
/// with the wheel) or always the whole window. Tab switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DetectMode {
    #[default]
    Element,
    Window,
}

/// The highlighted rect from the candidate chain under the cursor: smallest first, always
/// ending with the window itself, so index 0 is the deepest element and the last entry is the
/// window. `None` for an empty chain. Window mode ignores the level; element mode clamps it
/// into the chain. Pure, so the Tab / wheel rules are unit tested.
pub fn pick(chain: &[Rect], mode: DetectMode, level: i32) -> Option<Rect> {
    let last = chain.len().checked_sub(1)?;
    let index = match mode {
        DetectMode::Window => last,
        DetectMode::Element => usize::try_from(level).map_or(0, |l| l.min(last)),
    };
    chain.get(index).copied()
}

pub fn toggle(mode: DetectMode) -> DetectMode {
    match mode {
        DetectMode::Element => DetectMode::Window,
        DetectMode::Window => DetectMode::Element,
    }
}

/// One wheel notch over a chain of `count` candidates. Snipaste-style, scrolling in window
/// mode switches back to element detection; it starts from the window level so the highlight
/// does not jump, and the notch then applies.
pub fn wheel(mode: DetectMode, level: i32, count: usize, outward: bool) -> (DetectMode, i32) {
    let top = i32::try_from(count.saturating_sub(1)).unwrap_or(i32::MAX);
    let from = match mode {
        DetectMode::Window => top,
        DetectMode::Element => level,
    };
    let step = if outward { 1 } else { -1 };
    (DetectMode::Element, from.saturating_add(step).clamp(0, top))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: Rect = Rect::new(110.0, 110.0, 40.0, 20.0);
    const PANEL: Rect = Rect::new(100.0, 100.0, 300.0, 200.0);
    const WINDOW: Rect = Rect::new(50.0, 50.0, 800.0, 600.0);
    const CHAIN: [Rect; 3] = [BUTTON, PANEL, WINDOW];

    // ---------------------------------------------------------------- pick ---

    #[test]
    fn pick_in_window_mode_returns_the_window_whatever_the_level() {
        assert_eq!(pick(&CHAIN, DetectMode::Window, 0), Some(WINDOW));
        assert_eq!(pick(&CHAIN, DetectMode::Window, 1), Some(WINDOW));
    }

    #[test]
    fn pick_in_element_mode_returns_the_entry_at_the_level() {
        for (level, expected_index) in [(0, 0), (1, 1), (2, 2)] {
            assert_eq!(
                pick(&CHAIN, DetectMode::Element, level),
                Some(CHAIN[expected_index])
            );
        }
    }

    #[test]
    fn pick_in_element_mode_clamps_the_level_into_the_chain() {
        for (level, expected_index) in [(-3, 0), (3, 2), (99, 2)] {
            assert_eq!(
                pick(&CHAIN, DetectMode::Element, level),
                Some(CHAIN[expected_index])
            );
        }
    }

    #[test]
    fn pick_from_an_empty_chain_returns_nothing() {
        for mode in [DetectMode::Element, DetectMode::Window] {
            assert_eq!(pick(&[], mode, 0), None);
        }
    }

    #[test]
    fn pick_from_a_single_entry_chain_returns_that_entry() {
        // A window whose UIA scan has not landed yet: the window rect is all there is.
        let rows = [
            (DetectMode::Element, 0),
            (DetectMode::Element, 5),
            (DetectMode::Window, 0),
        ];
        for (mode, level) in rows {
            assert_eq!(pick(&[WINDOW], mode, level), Some(WINDOW));
        }
    }

    // ---------------------------------------------------------------- toggle ---

    #[test]
    fn toggle_switches_between_element_and_window_detection() {
        assert_eq!(toggle(DetectMode::Element), DetectMode::Window);
        assert_eq!(toggle(DetectMode::Window), DetectMode::Element);
    }

    // ---------------------------------------------------------------- wheel ---

    #[test]
    fn wheel_in_element_mode_walks_outward_and_inward() {
        assert_eq!(
            wheel(DetectMode::Element, 0, 3, true),
            (DetectMode::Element, 1)
        );
        assert_eq!(
            wheel(DetectMode::Element, 1, 3, false),
            (DetectMode::Element, 0)
        );
    }

    #[test]
    fn wheel_in_element_mode_stops_at_both_ends_of_the_chain() {
        assert_eq!(
            wheel(DetectMode::Element, 2, 3, true),
            (DetectMode::Element, 2)
        );
        assert_eq!(
            wheel(DetectMode::Element, 0, 3, false),
            (DetectMode::Element, 0)
        );
    }

    #[test]
    fn wheel_in_window_mode_switches_back_to_element_detection_from_the_window_level() {
        // Snipaste: scrolling enters element detection. Starting from the window keeps the
        // highlight where it was, so the first inward step lands one level inside it.
        assert_eq!(
            wheel(DetectMode::Window, 0, 3, false),
            (DetectMode::Element, 1)
        );
        assert_eq!(
            wheel(DetectMode::Window, 0, 3, true),
            (DetectMode::Element, 2)
        );
    }

    #[test]
    fn wheel_with_a_single_candidate_stays_at_level_zero() {
        for count in [0, 1] {
            assert_eq!(
                wheel(DetectMode::Element, 0, count, true),
                (DetectMode::Element, 0)
            );
            assert_eq!(
                wheel(DetectMode::Window, 0, count, false),
                (DetectMode::Element, 0)
            );
        }
    }
}
