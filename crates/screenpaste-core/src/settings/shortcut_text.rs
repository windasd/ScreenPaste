//! How the settings windows name an in-app action and spell a key
//! (C# `Settings/ShortcutText.cs`).
//!
//! The C# version asked the Win32 keyboard layout what a key types; here the platform layer
//! passes that in: `key_text` gives what a key types with no modifier held (C#
//! `KeyboardLayout.UnshiftedText`) and `shifted_key_of` the key that types a character with
//! Shift alone, as that key types unshifted (C# `KeyboardLayout.ShiftedKeyOf`).

use super::loc;
use super::shortcut_actions::ShortcutAction;
use crate::input::key::Key;
use crate::input::key_chord::KeyChord;
use crate::input::shortcut_key::{ShortcutKey, ShortcutKeyKind};

/// "Copy", "Move the area or annotation ↑".
pub fn name(action: &ShortcutAction) -> String {
    match action.label_arg {
        Some(arg) => loc::tf(action.label_key, &[&arg]),
        None => loc::t(action.label_key),
    }
}

/// "Ctrl+T", "[", "Shift+1" for the "!" Shift+1 types on the current layout, "Shift+[" for
/// Shift+OemOpenBrackets ([`ShortcutKey::to_display_string`]), or "Shift (tap)" for a
/// modifier tapped on its own. Tooltips and menus keep the stored text.
pub fn key(
    key: ShortcutKey,
    shifted_key_of: &dyn Fn(char) -> Option<String>,
    key_text: &dyn Fn(Key) -> Option<String>,
) -> String {
    match key.kind() {
        ShortcutKeyKind::Tap => loc::tf("keys.tap", &[&key]),
        ShortcutKeyKind::Chord | ShortcutKeyKind::Character => {
            key.to_display_string(shifted_key_of, key_text)
        }
    }
}

/// A global hotkey as its field shows it ("Shift+[" for "Shift+OemOpenBrackets"); text that
/// names no key as it is.
pub fn gesture(gesture: &str, key_text: &dyn Fn(Key) -> Option<String>) -> String {
    KeyChord::parse(gesture).map_or_else(
        || gesture.to_owned(),
        |chord| chord.to_display_string(key_text),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::key::ModifierKeys;
    use crate::settings::shortcut_actions::{by_id, capture_shortcuts};

    /// A US layout: "!" is Shift+1.
    fn us_shifted_key_of(c: char) -> Option<String> {
        (c == '!').then(|| "1".to_owned())
    }

    /// A US layout's "[" key.
    fn us_key_text(key: Key) -> Option<String> {
        (key == Key::OemOpenBrackets).then(|| "[".to_owned())
    }

    #[test]
    fn name_fills_in_a_directional_actions_arrow() {
        let action = by_id(capture_shortcuts::MOVE_UP).unwrap_or_else(|| unreachable!());

        assert!(name(action).contains('↑'), "{}", name(action));
    }

    #[test]
    fn key_spells_a_shifted_symbol_and_a_punctuation_chord_by_the_layout() {
        let spell = |k| key(k, &us_shifted_key_of, &us_key_text);

        assert_eq!(spell(ShortcutKey::char('!', ModifierKeys::NONE)), "Shift+1");
        assert_eq!(
            spell(ShortcutKey::chord(
                Key::OemOpenBrackets,
                ModifierKeys::SHIFT
            )),
            "Shift+["
        );
        assert_eq!(
            spell(ShortcutKey::chord(Key::T, ModifierKeys::CONTROL)),
            "Ctrl+T"
        );
    }

    #[test]
    fn key_names_a_tap_by_its_modifier() {
        let text = key(
            ShortcutKey::tap(ModifierKeys::SHIFT),
            &us_shifted_key_of,
            &us_key_text,
        );

        assert!(text.contains("Shift"), "{text}");
    }

    #[test]
    fn gesture_shows_a_punctuation_key_by_its_character_and_other_text_as_it_is() {
        assert_eq!(gesture("Shift+OemOpenBrackets", &us_key_text), "Shift+[");
        assert_eq!(gesture("Ctrl+F1", &us_key_text), "Ctrl+F1");
        assert_eq!(gesture("Ctrl+Nope", &us_key_text), "Ctrl+Nope");
    }
}
