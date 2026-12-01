//! Parses human-friendly hotkey strings ("F1", "Ctrl+Shift+A", "Ctrl+Z") and converts the
//! global hotkeys (`GlobalHotkeyTable`) into Win32 `RegisterHotKey` args (the pure half of
//! C# `Native/HotkeyGesture.cs`; the platform layer makes the Win32 call).

use super::key::ModifierKeys;
use super::key_chord::KeyChord;

/// `RegisterHotKey` modifier flags.
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
/// Not set by [`to_win32`]: the platform layer adds it when registering, so holding a
/// hotkey down does not fire it again and again.
pub const MOD_NOREPEAT: u32 = 0x4000;

/// What `RegisterHotKey` takes for a gesture: its modifier flags and virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Win32Hotkey {
    pub modifiers: u32,
    pub virtual_key: u32,
}

/// Parse a gesture string as WPF's `KeyGestureConverter` did; `None` if invalid (a bare
/// letter or digit needs Ctrl, Alt or Win: [`KeyChord::parse_gesture`]).
pub fn parse(text: &str) -> Option<KeyChord> {
    KeyChord::parse_gesture(text)
}

/// Convert a gesture string to (Win32 modifier flags, virtual-key) for `RegisterHotKey`;
/// `None` when it does not parse or names a key with no virtual-key code.
pub fn to_win32(text: &str) -> Option<Win32Hotkey> {
    let gesture = parse(text)?;
    let modifiers = [
        (ModifierKeys::ALT, MOD_ALT),
        (ModifierKeys::CONTROL, MOD_CONTROL),
        (ModifierKeys::SHIFT, MOD_SHIFT),
        (ModifierKeys::WINDOWS, MOD_WIN),
    ]
    .iter()
    .filter(|(m, _)| gesture.modifiers.contains(*m))
    .fold(0, |flags, &(_, flag)| flags | flag);

    let virtual_key = gesture.key.to_vk();
    (virtual_key != 0).then_some(Win32Hotkey {
        modifiers,
        virtual_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::key::Key;

    #[test]
    fn to_win32_maps_every_modifier_to_its_register_hot_key_flag() {
        let rows = [
            ("F3", 0, 0x72),
            ("Alt+F1", MOD_ALT, 0x70),
            ("Ctrl+F1", MOD_CONTROL, 0x70),
            ("Shift+F3", MOD_SHIFT, 0x72),
            ("Win+Shift+S", MOD_WIN | MOD_SHIFT, 0x53),
            (
                "Ctrl+Alt+Shift+Win+A",
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN,
                0x41,
            ),
        ];
        for (text, modifiers, virtual_key) in rows {
            assert_eq!(
                to_win32(text),
                Some(Win32Hotkey {
                    modifiers,
                    virtual_key
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn to_win32_refuses_what_does_not_parse_and_a_bare_letter() {
        for text in ["", "  ", "Ctrl+Nope", "C", "Shift+1"] {
            assert_eq!(to_win32(text), None, "{text:?}");
        }
    }

    #[test]
    fn to_win32_refuses_a_key_with_no_virtual_key_code() {
        assert_eq!(Key::LineFeed.to_vk(), 0); // precondition
        assert_eq!(to_win32("Ctrl+LineFeed"), None);
    }
}
