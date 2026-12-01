//! A key plus the exact modifiers held with it (C# `Input/KeyChord.cs`).

use std::fmt;

use super::key::{Key, ModifierKeys};

/// Ctrl, Alt or Win: the modifiers that make a key a command rather than typing.
pub(crate) const COMMAND_MODIFIERS: ModifierKeys = ModifierKeys::CONTROL
    .union(ModifierKeys::ALT)
    .union(ModifierKeys::WINDOWS);

/// Spellings KeyGesture's KeyConverter accepts besides the enum names (matched ignoring case).
const ALIASES: [(&str, Key); 21] = [
    ("Esc", Key::Escape),
    ("Enter", Key::Enter),
    ("Del", Key::Delete),
    ("Ins", Key::Insert),
    ("Backspace", Key::Back),
    ("Bksp", Key::Back),
    ("PgUp", Key::PageUp),
    ("PgDn", Key::PageDown),
    ("PrtSc", Key::PrintScreen),
    ("Semicolon", Key::OemSemicolon),
    ("Plus", Key::OemPlus),
    ("Comma", Key::OemComma),
    ("Minus", Key::OemMinus),
    ("Period", Key::OemPeriod),
    ("Question", Key::OemQuestion),
    ("Tilde", Key::OemTilde),
    ("OpenBrackets", Key::OemOpenBrackets),
    ("Pipe", Key::OemPipe),
    ("CloseBrackets", Key::OemCloseBrackets),
    ("Quotes", Key::OemQuotes),
    ("Backslash", Key::OemBackslash),
];

/// A key plus the exact set of modifiers held with it, parsed from and written as the
/// human-friendly strings settings.json uses ("Ctrl+Shift+S", "F3", "R", "Shift+R").
///
/// Exists because WPF's `KeyGesture` refuses a bare letter or digit, while Snipaste's in-app
/// keys (R, C, 1 ...) are exactly that. Every string KeyGesture accepted parses to the same
/// key and modifiers here, so existing settings keep their meaning. Pure (no dispatcher, no
/// culture-dependent casing), so it is unit tested directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub key: Key,
    pub modifiers: ModifierKeys,
}

impl KeyChord {
    pub const fn new(key: Key, modifiers: ModifierKeys) -> Self {
        Self { key, modifiers }
    }

    /// Parse "Ctrl+Alt+C", "Shift+R", "1", "OemComma" ...; `None` when the text is empty,
    /// names an unknown key or modifier, or holds only modifiers.
    pub fn parse(text: &str) -> Option<KeyChord> {
        if text.trim().is_empty() {
            return None;
        }
        let (modifiers, key_text) = match text.rsplit_once('+') {
            Some((modifier_text, key_text)) => (parse_modifiers(modifier_text)?, key_text),
            None => (ModifierKeys::NONE, text),
        };
        let key = parse_key(key_text.trim())?;
        Some(KeyChord::new(key, modifiers))
    }

    /// Parse a user-configurable command gesture (UndoHotkey, CopyHotkey ...). Same as
    /// [`KeyChord::parse`], but keeps KeyGesture's rule that a letter or digit needs Ctrl,
    /// Alt or Win, so a hand-edited "C" in settings.json stays unbound as it always did
    /// instead of firing while the user works. Function keys, Delete, OemComma ... may stand
    /// alone.
    pub fn parse_gesture(text: &str) -> Option<KeyChord> {
        Self::parse(text).filter(|chord| {
            !is_letter_or_digit(chord.key) || chord.modifiers.intersects(COMMAND_MODIFIERS)
        })
    }

    /// True when the pressed key and the held modifiers are exactly this chord (so
    /// Ctrl+Shift+Z never matches Ctrl+Z). Pass the effective key from
    /// [`super::key_input_normalizer`].
    pub fn matches(self, key: Key, modifiers: ModifierKeys) -> bool {
        self.key == key && self.modifiers == modifiers
    }

    /// Whether `key` can be the key of a chord: not None, not a modifier key and not one of
    /// WPF's System / ImeProcessed / DeadCharProcessed stand-ins.
    pub fn is_chord_key(key: Key) -> bool {
        !matches!(
            key,
            Key::None | Key::System | Key::ImeProcessed | Key::DeadCharProcessed
        ) && !key.is_modifier()
    }

    /// A punctuation key (OemSemicolon ... OemBackslash), whose character depends on the
    /// keyboard layout.
    pub fn is_punctuation_key(key: Key) -> bool {
        (Key::OemSemicolon..=Key::OemBackslash).contains(&key)
    }

    /// As the settings windows show it: a punctuation key as the character `key_text` says it
    /// types unshifted ("Shift+[" for Shift+OemOpenBrackets), anything else as `to_string`.
    pub fn to_display_string(self, key_text: &dyn Fn(Key) -> Option<String>) -> String {
        if Self::is_punctuation_key(self.key) {
            if let Some(text) = key_text(self.key).filter(|t| single_char(t).is_some()) {
                return modifier_prefix(self.modifiers) + &text;
            }
        }
        self.to_string()
    }
}

/// Modifiers in the order the settings hotkey editor writes them, then the key.
impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&modifier_prefix(self.modifiers))?;
        f.write_str(&key_name(self.key))
    }
}

/// "Ctrl+Alt+Shift+Win+" for the modifiers held, in the settings editor's order.
pub(crate) fn modifier_prefix(modifiers: ModifierKeys) -> String {
    [
        (ModifierKeys::CONTROL, "Ctrl+"),
        (ModifierKeys::ALT, "Alt+"),
        (ModifierKeys::SHIFT, "Shift+"),
        (ModifierKeys::WINDOWS, "Win+"),
    ]
    .iter()
    .filter(|(m, _)| modifiers.contains(*m))
    .map(|&(_, text)| text)
    .collect()
}

/// One modifier name ("Ctrl", "control", "Win" ...), ignoring case.
pub(crate) fn parse_modifier(token: &str) -> Option<ModifierKeys> {
    match token.to_uppercase().as_str() {
        "CTRL" | "CONTROL" => Some(ModifierKeys::CONTROL),
        "SHIFT" => Some(ModifierKeys::SHIFT),
        "ALT" => Some(ModifierKeys::ALT),
        "WIN" | "WINDOWS" => Some(ModifierKeys::WINDOWS),
        _ => None,
    }
}

/// "Ctrl+Shift" as flags; `None` when any token is not a modifier.
pub(crate) fn parse_modifiers(text: &str) -> Option<ModifierKeys> {
    text.split('+').try_fold(ModifierKeys::NONE, |held, token| {
        parse_modifier(token.trim()).map(|m| held | m)
    })
}

/// The text's only character when it is one UTF-16 unit long (C# `text.Length == 1`).
pub(crate) fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.len_utf16() == 1 => Some(c),
        _ => None,
    }
}

fn is_letter_or_digit(key: Key) -> bool {
    key.is_letter() || key.is_digit()
}

fn parse_key(token: &str) -> Option<Key> {
    if let Some(c) = single_char(token) {
        let mut upper = c.to_uppercase();
        return match (upper.next(), upper.next()) {
            (Some(u @ '0'..='9'), None) => Key::D0.offset(u as i32 - '0' as i32),
            (Some(u @ 'A'..='Z'), None) => Key::A.offset(u as i32 - 'A' as i32),
            _ => None,
        };
    }

    if let Some(&(_, key)) = ALIASES.iter().find(|(n, _)| n.eq_ignore_ascii_case(token)) {
        return Some(key);
    }

    // Enum.TryParse also accepts numbers ("12") and comma lists ("A,B"); an enum name is
    // letters and digits starting with a letter, so anything else is rejected up front.
    let starts_with_letter = token
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic());
    if !starts_with_letter || !token.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Key::from_name(token).filter(|&key| KeyChord::is_chord_key(key))
}

/// Names for enum values that carry two (Return/Enter, Prior/PageUp ...), plus the friendlier
/// spellings the toolbar tooltips show; the digits as themselves.
fn key_name(key: Key) -> String {
    if key.is_digit() {
        return (key as u8 - Key::D0 as u8).to_string();
    }
    match key {
        Key::Escape => "Esc",
        Key::Return => "Enter",
        Key::Back => "Backspace",
        Key::Prior => "PageUp",
        Key::Next => "PageDown",
        Key::Capital => "CapsLock",
        Key::Snapshot => "PrintScreen",
        _ => key.name(),
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::hotkey_gesture;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
    const ALT: ModifierKeys = ModifierKeys::ALT;
    const WIN: ModifierKeys = ModifierKeys::WINDOWS;

    fn chord(key: Key, modifiers: ModifierKeys) -> KeyChord {
        KeyChord::new(key, modifiers)
    }

    // ---------------------------------------------------------------- parse ---

    #[test]
    fn parse_reads_the_key_and_its_modifiers() {
        let rows = [
            ("R", Key::R, NONE),
            ("r", Key::R, NONE),
            ("1", Key::D1, NONE),
            ("0", Key::D0, NONE),
            ("Shift+R", Key::R, SHIFT),
            ("OemComma", Key::OemComma, NONE),
            ("Ctrl+Insert", Key::Insert, CTRL),
            ("Ctrl+Alt+C", Key::C, CTRL | ALT),
            (" ctrl + shift + s ", Key::S, CTRL | SHIFT),
            ("Control+Z", Key::Z, CTRL),
            ("Win+Shift+S", Key::S, WIN | SHIFT),
            ("Esc", Key::Escape, NONE),
            ("Escape", Key::Escape, NONE),
            ("Enter", Key::Enter, NONE),
            ("Del", Key::Delete, NONE),
            ("F3", Key::F3, NONE),
            ("Shift+F3", Key::F3, SHIFT),
            ("Ctrl+Comma", Key::OemComma, CTRL),
        ];
        for (text, key, modifiers) in rows {
            assert_eq!(
                KeyChord::parse(text),
                Some(chord(key, modifiers)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn parse_returns_none_for_text_that_is_not_a_chord() {
        let rows = [
            "",
            "   ",
            "+",
            "Ctrl+",
            "Ctrl++",
            "Ctrl",         // a modifier on its own is not a chord
            "Ctrl+Shift",   //
            "Hyper+A",      // unknown modifier
            "Ctrl+Z+Y",     // Z is not a modifier
            "12",           // Enum.TryParse would read this as (Key)12
            "-1",           //
            "NotAKey",      //
            "A,B",          // Enum.TryParse would OR these together
            "ImeProcessed", // pseudo keys never arrive as a real key
        ];
        for text in rows {
            assert_eq!(KeyChord::parse(text), None, "{text:?}");
        }
    }

    /// Ported from `TryParse_ReportsSuccessAndTheChord`: `Option` stands in for TryParse.
    #[test]
    fn parse_reports_success_and_the_chord() {
        assert_eq!(
            KeyChord::parse("Ctrl+Shift+Z"),
            Some(chord(Key::Z, CTRL | SHIFT))
        );
    }

    /// Settings files written before KeyChord existed hold KeyGesture strings; every one that
    /// parsed then must mean the same chord now. The expected chord is what WPF's
    /// KeyGestureConverter gave for the text.
    #[test]
    fn parse_agrees_with_key_gesture_for_strings_that_already_parse() {
        let rows = [
            ("Ctrl+Z", Key::Z, CTRL),
            ("Ctrl+Y", Key::Y, CTRL),
            ("Ctrl+C", Key::C, CTRL),
            ("Ctrl+S", Key::S, CTRL),
            ("Ctrl+Shift+S", Key::S, CTRL | SHIFT),
            ("F1", Key::F1, NONE),
            ("F2", Key::F2, NONE),
            ("Ctrl+Shift+A", Key::A, CTRL | SHIFT),
            ("Ctrl+Alt+Shift+F5", Key::F5, CTRL | ALT | SHIFT),
            ("Control+Shift+Z", Key::Z, CTRL | SHIFT),
            ("Ctrl+OemComma", Key::OemComma, CTRL),
            ("Ctrl+Plus", Key::OemPlus, CTRL),
            ("Ctrl+Minus", Key::OemMinus, CTRL),
            ("Ctrl+Insert", Key::Insert, CTRL),
            ("Shift+F3", Key::F3, SHIFT),
            ("Ctrl+F1", Key::F1, CTRL),
            ("Delete", Key::Delete, NONE),
            ("Ctrl+Enter", Key::Enter, CTRL),
            ("Ctrl+Back", Key::Back, CTRL),
            ("Alt+PageDown", Key::PageDown, ALT),
        ];
        for (text, key, modifiers) in rows {
            let gesture = hotkey_gesture::parse(text);
            assert_eq!(
                gesture,
                Some(chord(key, modifiers)),
                "precondition {text:?}"
            );

            assert_eq!(KeyChord::parse(text), gesture, "{text:?}");
        }
    }

    // ---------------------------------------------------------------- gesture ---

    /// The configurable gestures (UndoHotkey ...) keep KeyGesture's rule: a letter or digit
    /// needs Ctrl, Alt or Win, so a hand-edited "C" cannot fire while the user works.
    #[test]
    fn parse_gesture_rejects_what_key_gesture_rejected() {
        for text in ["C", "z", "1", "Shift+C", "Shift+1", "", "NotAKey"] {
            assert_eq!(hotkey_gesture::parse(text), None, "precondition {text:?}");

            assert_eq!(KeyChord::parse_gesture(text), None, "{text:?}");
        }
    }

    #[test]
    fn parse_gesture_accepts_what_key_gesture_accepted() {
        let rows = [
            ("Ctrl+C", Key::C, CTRL),
            ("Alt+1", Key::D1, ALT),
            ("Win+Shift+S", Key::S, WIN | SHIFT),
            ("Ctrl+Shift+Z", Key::Z, CTRL | SHIFT),
            ("F3", Key::F3, NONE),
            ("Shift+F3", Key::F3, SHIFT),
            ("Delete", Key::Delete, NONE),
            ("Insert", Key::Insert, NONE),
            ("NumPad1", Key::NumPad1, NONE),
            ("Shift+OemComma", Key::OemComma, SHIFT),
        ];
        for (text, key, modifiers) in rows {
            let gesture = hotkey_gesture::parse(text);
            assert_eq!(
                gesture,
                Some(chord(key, modifiers)),
                "precondition {text:?}"
            );

            assert_eq!(KeyChord::parse_gesture(text), gesture, "{text:?}");
        }
    }

    // ---------------------------------------------------------------- format ---

    #[test]
    fn to_string_writes_modifiers_in_the_settings_editor_order() {
        let rows = [
            (Key::R, NONE, "R"),
            (Key::D1, NONE, "1"),
            (Key::R, SHIFT, "Shift+R"),
            (Key::OemComma, NONE, "OemComma"),
            (Key::Insert, CTRL, "Ctrl+Insert"),
            (Key::C, CTRL | ALT, "Ctrl+Alt+C"),
            (Key::S, SHIFT | CTRL, "Ctrl+Shift+S"),
            (Key::F5, WIN | SHIFT | ALT | CTRL, "Ctrl+Alt+Shift+Win+F5"),
            (Key::Escape, NONE, "Esc"),
            (Key::Enter, NONE, "Enter"),
            (Key::PageDown, NONE, "PageDown"),
            (Key::Back, CTRL, "Ctrl+Backspace"),
        ];
        for (key, modifiers, expected) in rows {
            assert_eq!(chord(key, modifiers).to_string(), expected);
        }
    }

    /// A US layout's unshifted characters; R's "r" shows a letter keeps its name all the same.
    fn us_key_text(key: Key) -> Option<String> {
        match key {
            Key::OemOpenBrackets => Some("[".into()),
            Key::OemPlus => Some("=".into()),
            Key::OemComma => Some(",".into()),
            Key::R => Some("r".into()),
            _ => None,
        }
    }

    #[test]
    fn to_display_string_names_a_punctuation_key_by_the_character_it_types() {
        let rows = [
            (Key::OemOpenBrackets, SHIFT, "Shift+["),
            (Key::OemPlus, CTRL, "Ctrl+="),
            (Key::OemComma, CTRL | SHIFT, "Ctrl+Shift+,"),
            (Key::OemQuestion, CTRL, "Ctrl+OemQuestion"), // types nothing (a dead key): its name
            (Key::R, SHIFT, "Shift+R"),
            (Key::F1, NONE, "F1"),
            (Key::Escape, NONE, "Esc"),
        ];
        for (key, modifiers, shown) in rows {
            assert_eq!(chord(key, modifiers).to_display_string(&us_key_text), shown);
        }
    }

    #[test]
    fn parse_then_format_round_trips() {
        let rows = [
            "R",
            "1",
            "Shift+R",
            "OemComma",
            "Ctrl+Insert",
            "Ctrl+Alt+C",
            "Ctrl+Shift+Z",
            "Esc",
            "Enter",
            "F12",
        ];
        for text in rows {
            let parsed = KeyChord::parse(text);
            assert!(parsed.is_some(), "{text:?}");
            assert_eq!(parsed.map(|c| c.to_string()).as_deref(), Some(text));
        }
    }

    /// Every real key survives a format/parse cycle, including the ones whose enum value has
    /// two names (Enter/Return, PageUp/Prior ...).
    #[test]
    fn format_then_parse_round_trips_for_every_real_key() {
        let failures: Vec<String> = (0..=u8::MAX)
            .map_while(Key::from_u8)
            .filter(|&key| KeyChord::is_chord_key(key))
            .map(|key| chord(key, CTRL))
            .filter(|&c| KeyChord::parse(&c.to_string()) != Some(c))
            .map(|c| format!("{:?} -> \"{c}\"", c.key))
            .collect();

        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn is_chord_key_rejects_modifiers_and_pseudo_keys() {
        let rows = [
            Key::None,
            Key::LeftShift,
            Key::RightCtrl,
            Key::LeftAlt,
            Key::LWin,
            Key::System,
            Key::ImeProcessed,
            Key::DeadCharProcessed,
        ];
        for key in rows {
            assert!(!KeyChord::is_chord_key(key), "{key:?}");
        }
    }

    // ---------------------------------------------------------------- match ---

    #[test]
    fn matches_requires_the_exact_modifier_set() {
        let undo = chord(Key::Z, CTRL);

        assert!(undo.matches(Key::Z, CTRL));
        assert!(!undo.matches(Key::Z, CTRL | SHIFT)); // Ctrl+Shift+Z is not Undo
        assert!(!undo.matches(Key::Z, NONE));
        assert!(!undo.matches(Key::Y, CTRL));
    }

    #[test]
    fn matches_bare_key_only_without_modifiers() {
        let r = chord(Key::R, NONE);

        assert!(r.matches(Key::R, NONE));
        assert!(!r.matches(Key::R, SHIFT));
    }
}
