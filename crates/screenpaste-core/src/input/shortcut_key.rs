//! A key an in-app action listens to: a chord, a typed character or a modifier tap
//! (C# `Input/ShortcutKey.cs`).

use std::fmt;

use super::key::{Key, ModifierKeys};
use super::key_chord::{
    COMMAND_MODIFIERS, KeyChord, modifier_prefix, parse_modifier, parse_modifiers, single_char,
};

/// What a [`ShortcutKey`] listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutKeyKind {
    /// A key with exactly these modifiers ("Ctrl+T", "R", "Shift+R").
    Chord,
    /// The character a key types, wherever the keyboard layout puts it ("[", "!").
    Character,
    /// A modifier pressed and released on its own ("Shift": the loupe's format).
    Tap,
}

/// One key event an in-app action can be bound to, as [`ShortcutKey::matches`] sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyInput {
    /// The effective key pressed ([`super::key_input_normalizer`]); None for typing or a tap.
    pub key: Key,
    pub modifiers: ModifierKeys,
    /// What the pressed key types on the current layout with no modifier held, or `None`.
    pub layout_text: Option<String>,
    /// The character typed (TextInput), or `None` for a key press or a tap.
    pub text: Option<String>,
    /// The modifier tapped on its own ([`super::modifier_tap_tracker`]), or NONE.
    pub tap: ModifierKeys,
}

impl KeyInput {
    /// A key press whose unshifted character is unknown.
    pub fn press(key: Key, modifiers: ModifierKeys) -> Self {
        Self::press_with_layout_text(key, modifiers, None)
    }

    /// A key press, with what the key types on the current layout with no modifier held.
    pub fn press_with_layout_text(
        key: Key,
        modifiers: ModifierKeys,
        layout_text: Option<&str>,
    ) -> Self {
        Self {
            key,
            modifiers,
            layout_text: layout_text.map(str::to_owned),
            ..Self::default()
        }
    }

    pub fn typed(text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            ..Self::default()
        }
    }

    pub fn tapped(modifier: ModifierKeys) -> Self {
        Self {
            tap: modifier,
            ..Self::default()
        }
    }
}

/// A key an in-app action of the capture or a pin listens to, written in settings.json as
/// "Ctrl+T", "R", "1" (a chord), "[", "!", "Ctrl++" (a character) or "Shift" (a tap). Named
/// so as not to clash with WPF's KeyBinding.
///
/// Characters are for the keys whose place depends on the keyboard layout. One with no
/// modifier matches the character typed, whatever typed it (Shift, or AltGr on many European
/// layouts), and the key whose unshifted character it is; one with Ctrl, Alt or Win matches
/// that key with them, Shift or not. A top-row digit also matches the number pad's.
/// Pure, so it is unit tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutKey {
    kind: ShortcutKeyKind,
    key: Key,
    character: char,
    modifiers: ModifierKeys,
}

impl ShortcutKey {
    pub const fn chord(key: Key, modifiers: ModifierKeys) -> Self {
        Self {
            kind: ShortcutKeyKind::Chord,
            key,
            character: '\0',
            modifiers,
        }
    }

    /// A character binding; only its Ctrl / Alt / Win are kept (Shift is part of typing it).
    pub const fn char(character: char, modifiers: ModifierKeys) -> Self {
        Self {
            kind: ShortcutKeyKind::Character,
            key: Key::None,
            character,
            modifiers: ModifierKeys::from_bits(modifiers.bits() & COMMAND_MODIFIERS.bits()),
        }
    }

    pub const fn tap(modifier: ModifierKeys) -> Self {
        Self {
            kind: ShortcutKeyKind::Tap,
            key: Key::None,
            character: '\0',
            modifiers: modifier,
        }
    }

    pub fn kind(self) -> ShortcutKeyKind {
        self.kind
    }

    /// A chord's key; None otherwise.
    pub fn key(self) -> Key {
        self.key
    }

    /// A character binding's character; '\0' otherwise.
    pub fn character(self) -> char {
        self.character
    }

    /// A chord's exact modifiers, a character's Ctrl/Alt/Win, or the tapped modifier.
    pub fn modifiers(self) -> ModifierKeys {
        self.modifiers
    }

    /// Holds Ctrl, Alt or Win, so it can run while a text annotation is typed without ever
    /// firing mid-word.
    pub fn has_command_modifier(self) -> bool {
        self.kind != ShortcutKeyKind::Tap && self.modifiers.intersects(COMMAND_MODIFIERS)
    }

    /// A symbol that can only be a character binding: not a letter, digit or space.
    pub fn is_character(c: char) -> bool {
        !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
    }

    /// Read a binding from settings.json; `None` when no key can be it.
    pub fn parse(text: &str) -> Option<ShortcutKey> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if let Some(c) = single_char(text) {
            return if Self::is_character(c) {
                Some(Self::char(c, ModifierKeys::NONE))
            } else {
                chord_of(text)
            };
        }
        if let Some(tapped) = parse_modifier(text) {
            return Some(Self::tap(tapped));
        }

        // "Ctrl++": the character is the last '+', and the one before it joins the modifiers.
        if let Some(modifier_text) = text.strip_suffix("++") {
            return character_with(modifier_text, '+');
        }
        let mut from_end = text.chars().rev();
        if let (Some(last), Some('+')) = (from_end.next(), from_end.next()) {
            if last.len_utf16() == 1 && Self::is_character(last) {
                let modifier_text = &text[..text.len() - last.len_utf8() - 1];
                return character_with(modifier_text, last);
            }
        }
        chord_of(text)
    }

    pub fn matches(self, input: &KeyInput) -> bool {
        match self.kind {
            ShortcutKeyKind::Chord => {
                input.key != Key::None
                    && same_key(self.key, input.key)
                    && self.modifiers == input.modifiers
            }
            ShortcutKeyKind::Character => self.matches_character(input),
            ShortcutKeyKind::Tap => !input.tap.is_empty() && input.tap == self.modifiers,
        }
    }

    /// Whether a key event could match both: the settings window's clash check.
    pub fn collides(self, other: ShortcutKey) -> bool {
        if self.kind != other.kind || self.modifiers != other.modifiers {
            return false;
        }
        match self.kind {
            ShortcutKeyKind::Chord => {
                same_key(self.key, other.key) || same_key(other.key, self.key)
            }
            ShortcutKeyKind::Character => self.character == other.character,
            ShortcutKeyKind::Tap => true,
        }
    }

    /// As the settings windows show it: a symbol with no modifier that the layout types with
    /// Shift reads as that Shift chord ("Shift+1" for "!", "Shift+[" for "{"), the key named
    /// by `shifted_key_of`; a chord on a punctuation key names it by its character, as
    /// `key_text` gives it ([`KeyChord::to_display_string`]); anything else as `to_string`.
    pub fn to_display_string(
        self,
        shifted_key_of: &dyn Fn(char) -> Option<String>,
        key_text: &dyn Fn(Key) -> Option<String>,
    ) -> String {
        match self.kind {
            ShortcutKeyKind::Chord => {
                KeyChord::new(self.key, self.modifiers).to_display_string(key_text)
            }
            ShortcutKeyKind::Character if self.modifiers.is_empty() => {
                match shifted_key_of(self.character) {
                    Some(key) => modifier_prefix(ModifierKeys::SHIFT) + &key,
                    None => self.to_string(),
                }
            }
            ShortcutKeyKind::Character | ShortcutKeyKind::Tap => self.to_string(),
        }
    }

    fn matches_character(self, input: &KeyInput) -> bool {
        if let Some(text) = &input.text {
            return !self.modifiers.intersects(COMMAND_MODIFIERS)
                && single_char(text) == Some(self.character);
        }
        let typed = input
            .layout_text
            .as_deref()
            .or_else(|| number_pad_character(input.key));
        input.key != Key::None
            && typed.and_then(single_char) == Some(self.character)
            && input.modifiers.without(ModifierKeys::SHIFT) == self.modifiers
    }
}

/// As settings.json writes it; [`ShortcutKey::parse`] reads it back.
impl fmt::Display for ShortcutKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ShortcutKeyKind::Chord => KeyChord::new(self.key, self.modifiers).fmt(f),
            ShortcutKeyKind::Character => {
                write!(f, "{}{}", modifier_prefix(self.modifiers), self.character)
            }
            ShortcutKeyKind::Tap => f.write_str(modifier_name(self.modifiers)),
        }
    }
}

/// What the number pad's operator keys type, on every layout.
fn number_pad_character(key: Key) -> Option<&'static str> {
    match key {
        Key::Add => Some("+"),
        Key::Subtract => Some("-"),
        Key::Multiply => Some("*"),
        Key::Divide => Some("/"),
        _ => None,
    }
}

/// The bound key itself, or the number pad's twin of a bound top-row digit.
fn same_key(bound: Key, pressed: Key) -> bool {
    bound == pressed
        || (bound.is_digit() && Key::NumPad0.offset(bound as i32 - Key::D0 as i32) == Some(pressed))
}

fn chord_of(text: &str) -> Option<ShortcutKey> {
    KeyChord::parse(text).map(|chord| ShortcutKey::chord(chord.key, chord.modifiers))
}

/// A character with Ctrl, Alt or Win before it; Shift is part of typing it.
fn character_with(modifier_text: &str, character: char) -> Option<ShortcutKey> {
    let modifiers = parse_modifiers(modifier_text)?;
    if modifiers.contains(ModifierKeys::SHIFT) || !modifiers.intersects(COMMAND_MODIFIERS) {
        return None;
    }
    Some(ShortcutKey::char(character, modifiers))
}

fn modifier_name(modifier: ModifierKeys) -> &'static str {
    if modifier == ModifierKeys::CONTROL {
        "Ctrl"
    } else if modifier == ModifierKeys::ALT {
        "Alt"
    } else if modifier == ModifierKeys::WINDOWS {
        "Win"
    } else {
        "Shift"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
    const ALT: ModifierKeys = ModifierKeys::ALT;

    fn parsed(text: &str) -> ShortcutKey {
        ShortcutKey::parse(text).unwrap_or_else(|| panic!("{text:?} should parse"))
    }

    fn press(key: Key, modifiers: ModifierKeys, layout_text: Option<&str>) -> KeyInput {
        KeyInput::press_with_layout_text(key, modifiers, layout_text)
    }

    // ---- parsing ----

    #[test]
    fn parse_reads_a_chord() {
        let rows = [
            ("Ctrl+T", Key::T, CTRL),
            ("R", Key::R, NONE),
            ("Shift+R", Key::R, SHIFT),
            ("1", Key::D1, NONE),
            ("Ctrl+Shift+Tab", Key::Tab, CTRL | SHIFT),
            ("Esc", Key::Escape, NONE),
            ("Up", Key::Up, NONE),
            ("Apps", Key::Apps, NONE),
        ];
        for (text, key, modifiers) in rows {
            let binding = ShortcutKey::parse(text);

            assert_eq!(
                binding,
                Some(ShortcutKey::chord(key, modifiers)),
                "{text:?}"
            );
            assert_eq!(binding.map(ShortcutKey::kind), Some(ShortcutKeyKind::Chord));
        }
    }

    #[test]
    fn parse_reads_a_lone_symbol_as_a_typed_character() {
        for c in ['[', ']', ',', '.', '`', '!', '+', '-', '='] {
            assert_eq!(
                ShortcutKey::parse(&c.to_string()),
                Some(ShortcutKey::char(c, NONE)),
                "{c:?}"
            );
        }
    }

    #[test]
    fn parse_reads_a_character_with_command_modifiers() {
        let rows = [
            ("Ctrl++", '+', CTRL),
            ("Ctrl+=", '=', CTRL),
            ("Ctrl+-", '-', CTRL),
            ("Ctrl+Alt+[", '[', CTRL | ALT),
        ];
        for (text, character, modifiers) in rows {
            assert_eq!(
                ShortcutKey::parse(text),
                Some(ShortcutKey::char(character, modifiers)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn parse_reads_a_lone_modifier_as_a_tap() {
        let rows = [
            ("Shift", ModifierKeys::SHIFT),
            ("alt", ModifierKeys::ALT),
            ("Ctrl", ModifierKeys::CONTROL),
            ("Win", ModifierKeys::WINDOWS),
        ];
        for (text, modifier) in rows {
            assert_eq!(ShortcutKey::parse(text), Some(ShortcutKey::tap(modifier)));
        }
    }

    #[test]
    fn parse_rejects_what_no_key_can_be() {
        let rows = [
            "",
            "   ",
            "Ctrl+",
            "Ctrl+Shift",
            "Shift+[", // Shift is part of typing a character, not a modifier of it
            "Nope",
            "Ctrl+Nope",
            " ",
        ];
        for text in rows {
            assert_eq!(ShortcutKey::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn to_string_round_trips_through_parse() {
        let rows = [
            "Ctrl+T",
            "R",
            "Shift+R",
            "1",
            "[",
            "!",
            "Ctrl++",
            "Ctrl+Alt+[",
            "Shift",
            "Alt",
            "Esc",
            "Ctrl+Insert",
        ];
        for text in rows {
            let binding = parsed(text);

            assert_eq!(binding.to_string(), text);
            assert_eq!(ShortcutKey::parse(&binding.to_string()), Some(binding));
        }
    }

    #[test]
    fn parse_writes_modifiers_in_the_settings_order() {
        assert_eq!(parsed("shift+ctrl+z").to_string(), "Ctrl+Shift+Z");
    }

    // ---- matching a key press ----

    #[test]
    fn a_chord_matches_its_key_with_exactly_its_modifiers() {
        let undo = ShortcutKey::chord(Key::Z, CTRL);

        assert!(undo.matches(&KeyInput::press(Key::Z, CTRL)));
        assert!(!undo.matches(&KeyInput::press(Key::Z, CTRL | SHIFT)));
        assert!(!undo.matches(&KeyInput::press(Key::Z, NONE)));
        assert!(!undo.matches(&KeyInput::press(Key::Y, CTRL)));
    }

    #[test]
    fn a_top_row_digit_also_matches_the_number_pad_digit() {
        let one = ShortcutKey::chord(Key::D1, NONE);

        assert!(one.matches(&KeyInput::press(Key::D1, NONE)));
        assert!(one.matches(&KeyInput::press(Key::NumPad1, NONE)));
        assert!(!one.matches(&KeyInput::press(Key::NumPad2, NONE)));
        assert!(ShortcutKey::chord(Key::D6, CTRL).matches(&KeyInput::press(Key::NumPad6, CTRL)));
    }

    #[test]
    fn a_number_pad_digit_matches_only_itself() {
        let numpad_one = ShortcutKey::chord(Key::NumPad1, NONE);

        assert!(!numpad_one.matches(&KeyInput::press(Key::D1, NONE)));
        assert!(numpad_one.matches(&KeyInput::press(Key::NumPad1, NONE)));
    }

    #[test]
    fn a_character_matches_a_key_that_types_it_shift_or_not() {
        let equals = ShortcutKey::char('=', NONE);

        assert!(equals.matches(&press(Key::OemPlus, NONE, Some("="))));
        assert!(equals.matches(&press(Key::OemPlus, SHIFT, Some("="))));
        assert!(!equals.matches(&press(Key::OemPlus, CTRL, Some("="))));
        assert!(!equals.matches(&press(Key::OemMinus, NONE, Some("-"))));
        assert!(!equals.matches(&press(Key::OemPlus, NONE, None)));
    }

    #[test]
    fn a_character_with_ctrl_matches_its_key_with_ctrl_shift_or_not() {
        let opacity_up = ShortcutKey::char('=', CTRL);

        assert!(opacity_up.matches(&press(Key::OemPlus, CTRL, Some("="))));
        assert!(opacity_up.matches(&press(Key::OemPlus, CTRL | SHIFT, Some("="))));
        assert!(!opacity_up.matches(&press(Key::OemPlus, NONE, Some("="))));
    }

    #[test]
    fn a_character_matches_the_number_pad_key_that_types_it() {
        let rows = [
            (Key::Add, '+'),
            (Key::Subtract, '-'),
            (Key::Multiply, '*'),
            (Key::Divide, '/'),
        ];
        for (key, character) in rows {
            assert!(ShortcutKey::char(character, NONE).matches(&KeyInput::press(key, NONE)));
            assert!(ShortcutKey::char(character, CTRL).matches(&KeyInput::press(key, CTRL)));
        }
    }

    #[test]
    fn a_character_matches_the_same_character_typed_whatever_typed_it() {
        let bang = ShortcutKey::char('!', NONE);

        assert!(bang.matches(&KeyInput::typed("!")));
        assert!(!bang.matches(&KeyInput::typed("1")));
        assert!(!bang.matches(&press(Key::D1, SHIFT, Some("1"))));
    }

    #[test]
    fn a_character_with_ctrl_is_never_typed() {
        assert!(!ShortcutKey::char('+', CTRL).matches(&KeyInput::typed("+")));
    }

    #[test]
    fn a_chord_is_never_typed_nor_tapped() {
        let r = ShortcutKey::chord(Key::R, NONE);

        assert!(!r.matches(&KeyInput::typed("r")));
        assert!(!r.matches(&KeyInput::tapped(ModifierKeys::SHIFT)));
    }

    #[test]
    fn a_tap_matches_only_that_modifier_tapped() {
        let shift_tap = ShortcutKey::tap(ModifierKeys::SHIFT);

        assert!(shift_tap.matches(&KeyInput::tapped(ModifierKeys::SHIFT)));
        assert!(!shift_tap.matches(&KeyInput::tapped(ModifierKeys::ALT)));
        assert!(!shift_tap.matches(&KeyInput::press(Key::LeftShift, SHIFT)));
        assert!(!shift_tap.matches(&KeyInput::typed("A")));
    }

    // ---- telling which bindings can clash ----

    #[test]
    fn collides_is_true_for_the_same_key_or_digit_twin() {
        let d1 = ShortcutKey::chord(Key::D1, NONE);
        let numpad1 = ShortcutKey::chord(Key::NumPad1, NONE);

        assert!(d1.collides(d1));
        assert!(d1.collides(numpad1));
        assert!(numpad1.collides(d1));
        assert!(!d1.collides(ShortcutKey::chord(Key::D1, CTRL)));
        assert!(
            !ShortcutKey::char('[', NONE).collides(ShortcutKey::chord(Key::OemOpenBrackets, NONE))
        );
        assert!(ShortcutKey::tap(SHIFT).collides(ShortcutKey::tap(SHIFT)));
    }

    /// A US layout: "!" is Shift+1, "{" is Shift+[, "+" is Shift+=; "[" and "-" take no Shift.
    fn us_shifted_key_of(c: char) -> Option<String> {
        match c {
            '!' => Some("1".into()),
            '{' => Some("[".into()),
            '+' => Some("=".into()),
            _ => None,
        }
    }

    /// The same layout's punctuation keys, as they type unshifted.
    fn us_key_text(key: Key) -> Option<String> {
        match key {
            Key::OemOpenBrackets => Some("[".into()),
            Key::OemPlus => Some("=".into()),
            _ => None,
        }
    }

    #[test]
    fn to_display_string_spells_a_shifted_symbol_as_its_shift_chord() {
        let rows = [
            ("!", "Shift+1"),
            ("{", "Shift+["),
            ("+", "Shift+="),
            ("[", "["), // typed with no modifier: the key itself
            ("-", "-"),
            ("Ctrl++", "Ctrl++"), // with Ctrl it is the key that types "+" unshifted (the number pad's)
            ("Ctrl+=", "Ctrl+="),
            ("Ctrl+T", "Ctrl+T"),
            ("Shift+R", "Shift+R"),
            ("Shift+OemOpenBrackets", "Shift+["), // a chord on a punctuation key: its character
            ("Ctrl+OemPlus", "Ctrl+="),
            ("Shift", "Shift"), // a tap
        ];
        for (stored, shown) in rows {
            let key = parsed(stored);
            assert_eq!(
                key.to_display_string(&us_shifted_key_of, &us_key_text),
                shown,
                "{stored:?}"
            );
            assert_eq!(key.to_string(), stored); // settings.json keeps the character or the key's name
        }
    }

    #[test]
    fn has_command_modifier_tells_a_gesture_safe_to_run_while_typing() {
        assert!(ShortcutKey::chord(Key::S, CTRL).has_command_modifier());
        assert!(ShortcutKey::char('+', CTRL).has_command_modifier());
        assert!(!ShortcutKey::chord(Key::R, SHIFT).has_command_modifier());
        assert!(!ShortcutKey::char('[', NONE).has_command_modifier());
        assert!(!ShortcutKey::tap(ALT).has_command_modifier());
    }
}
