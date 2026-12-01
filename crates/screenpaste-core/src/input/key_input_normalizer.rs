//! The key the user actually pressed (C# `Input/KeyInputNormalizer.cs`).
//!
//! WPF reports Alt chords and F10 as [`Key::System`], keys an IME looked at as
//! [`Key::ImeProcessed`] (so a Chinese or Japanese IME turns C into ImeProcessed), and dead
//! keys as [`Key::DeadCharProcessed`], each with the real key in a side property.
//! KeyGesture.Matches unwraps these internally; key tables built on
//! [`super::key_chord::KeyChord`] need it done explicitly.

use super::key::Key;

/// The effective key, for an event with no dead-key side value.
pub fn effective(key: Key, system_key: Key, ime_processed_key: Key) -> Key {
    effective_with_dead_char(key, system_key, ime_processed_key, Key::None)
}

/// The effective key: the side value a WPF stand-in key carries, or the key itself.
pub fn effective_with_dead_char(
    key: Key,
    system_key: Key,
    ime_processed_key: Key,
    dead_char_processed_key: Key,
) -> Key {
    match key {
        Key::System => system_key,
        Key::ImeProcessed => ime_processed_key,
        Key::DeadCharProcessed => dead_char_processed_key,
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_unwraps_system_and_ime_processed_keys() {
        let rows = [
            (Key::C, Key::None, Key::None, Key::C),
            (Key::Escape, Key::None, Key::None, Key::Escape),
            (Key::System, Key::F10, Key::None, Key::F10),
            (Key::System, Key::LeftAlt, Key::None, Key::LeftAlt),
            (Key::System, Key::C, Key::None, Key::C), // Alt+C
            (Key::ImeProcessed, Key::None, Key::C, Key::C), // C with a CJK IME open
            (Key::ImeProcessed, Key::None, Key::Enter, Key::Enter),
        ];
        for (key, system_key, ime_key, expected) in rows {
            assert_eq!(effective(key, system_key, ime_key), expected, "{key:?}");
        }
    }

    #[test]
    fn effective_unwraps_dead_char_processed_keys() {
        let effective =
            effective_with_dead_char(Key::DeadCharProcessed, Key::None, Key::None, Key::OemQuotes);

        assert_eq!(effective, Key::OemQuotes);
    }

    #[test]
    fn effective_ignores_the_other_fields_for_an_ordinary_key() {
        let effective = effective_with_dead_char(Key::R, Key::F10, Key::C, Key::OemQuotes);

        assert_eq!(effective, Key::R);
    }
}
