//! Port of `src/ScreenPaste/Output/PasteDecision.cs`.
//!
//! The paste hotkey (Snipaste's F3): pin the clipboard, or, while the clipboard is what it
//! was at the last paste or when a pin was last closed, bring back the pins closed recently
//! instead. The close counts too, so a pin made from a capture (Ctrl+T) and closed comes back
//! even though nothing was ever pasted. Windows' clipboard sequence number tells a new
//! clipboard from the old one. Pure, so it is unit tested.

/// What the paste hotkey does this time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PasteChoice {
    /// Pin what the clipboard holds.
    Paste,
    /// Bring back the pin closed last (PinManager.RestoreLastClosed).
    Restore,
}

/// Decide what the paste hotkey does.
///
/// * `sequence_now` — GetClipboardSequenceNumber now; 0 when Windows would not say.
/// * `sequence_at_last_paste` — the number at the last paste; `None` before the first.
/// * `sequence_at_last_close` — the number when a pin was last closed recoverably; `None`
///   before the first.
/// * `closed_count` — how many closed pins can still be brought back.
pub fn decide(
    sequence_now: u32,
    sequence_at_last_paste: Option<u32>,
    sequence_at_last_close: Option<u32>,
    closed_count: usize,
) -> PasteChoice {
    let unchanged = sequence_now != 0
        && (sequence_at_last_paste == Some(sequence_now)
            || sequence_at_last_close == Some(sequence_now));
    if unchanged && closed_count > 0 {
        PasteChoice::Restore
    } else {
        PasteChoice::Paste
    }
}

#[cfg(test)]
mod tests {
    //! The paste hotkey (Snipaste's F3): it pins what the clipboard holds, but while the
    //! clipboard is unchanged since the last paste or since a pin was last closed, it brings
    //! back the pins closed recently instead. The clipboard's sequence number tells the two
    //! apart; 0 means Windows would not say (no clipboard access), and then it always pastes.

    use super::*;

    #[test]
    fn the_first_paste_pastes() {
        assert_eq!(PasteChoice::Paste, decide(7, None, None, 2));
    }

    #[test]
    fn a_new_clipboard_pastes_even_with_closed_pins() {
        assert_eq!(PasteChoice::Paste, decide(8, Some(7), Some(7), 2));
    }

    #[test]
    fn the_same_clipboard_with_a_closed_pin_restores() {
        assert_eq!(PasteChoice::Restore, decide(7, Some(7), None, 1));
    }

    #[test]
    fn the_same_clipboard_with_nothing_closed_pastes_again() {
        assert_eq!(PasteChoice::Paste, decide(7, Some(7), Some(7), 0));
    }

    #[test]
    fn an_unknown_sequence_always_pastes() {
        assert_eq!(PasteChoice::Paste, decide(0, Some(0), Some(0), 3));
    }

    #[test]
    fn a_pin_pinned_from_a_capture_and_closed_restores_without_any_paste_before() {
        // Ctrl+T in the capture, Esc on the pin, F3: the clipboard (an older copy) is what it
        // was when the pin closed, so the pin comes back rather than that older copy.
        assert_eq!(PasteChoice::Restore, decide(7, None, Some(7), 1));
    }

    #[test]
    fn a_copy_after_the_close_pastes_the_new_clipboard() {
        assert_eq!(PasteChoice::Paste, decide(8, None, Some(7), 1));
    }

    #[test]
    fn pressed_again_after_pasting_the_new_clipboard_restores() {
        assert_eq!(PasteChoice::Restore, decide(8, Some(8), Some(7), 1));
    }
}
