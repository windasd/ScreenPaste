//! Keys, modifiers and mouse buttons, mirroring WPF's `Key`, `ModifierKeys` and
//! `MouseButton`.
//!
//! The key names are WPF's, because settings.json stores them ("OemComma", "D1", "F3",
//! "NumPad1"), so a settings file written by the C# app keeps its meaning. The numeric
//! values are WPF's too: ported code compares ranges (`A..=Z`, `OemSemicolon..=OemBackslash`).

use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

pub use super::key_table::Key;
use super::key_table::{ALIASES, ALL, NAMES, VK_TABLE};

impl Key {
    /// The key with WPF value `value`, or `None` past the last key.
    pub fn from_u8(value: u8) -> Option<Key> {
        ALL.get(value as usize).copied()
    }

    /// The key `n` places after `self` (`Key::A.offset(2)` is `C`), or `None` past the end.
    pub fn offset(self, n: i32) -> Option<Key> {
        u8::try_from(self as i32 + n).ok().and_then(Key::from_u8)
    }

    /// The name `Enum.ToString()` gives in the C# app; aliases (`Enter`, `PageUp`, `Oem1`
    /// ...) share a value with the name listed here.
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    /// Parse a key name as `Enum.TryParse<Key>(text, ignoreCase: true)` does for names:
    /// any spelling of the enum's names and aliases, case-insensitively. Numbers are not
    /// accepted.
    pub fn from_name(text: &str) -> Option<Key> {
        if text.is_empty() {
            return None;
        }
        NAMES
            .iter()
            .position(|n| n.eq_ignore_ascii_case(text))
            .and_then(|i| Key::from_u8(i as u8))
            .or_else(|| {
                ALIASES
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(text))
                    .map(|&(_, k)| k)
            })
    }

    /// WPF's `KeyInterop.KeyFromVirtualKey`: the key for a Win32 virtual-key code. The
    /// generic Shift / Ctrl / Alt codes map to the left-hand keys; anything unknown is
    /// [`Key::None`].
    pub fn from_vk(vk: u32) -> Key {
        match vk {
            0x10 => Key::LeftShift,
            0x11 => Key::LeftCtrl,
            0x12 => Key::LeftAlt,
            _ => VK_TABLE
                .iter()
                .find(|&&(v, _)| v as u32 == vk)
                .map_or(Key::None, |&(_, k)| k),
        }
    }

    /// WPF's `KeyInterop.VirtualKeyFromKey`; 0 for keys with no virtual-key code
    /// (`None`, `System`, `ImeProcessed` stand-ins, `LineFeed`).
    pub fn to_vk(self) -> u32 {
        VK_TABLE
            .iter()
            .find(|&&(_, k)| k == self)
            .map_or(0, |&(v, _)| v as u32)
    }

    /// A..Z.
    pub fn is_letter(self) -> bool {
        (Key::A..=Key::Z).contains(&self)
    }

    /// The top-row digits D0..D9.
    pub fn is_digit(self) -> bool {
        (Key::D0..=Key::D9).contains(&self)
    }

    /// Shift, Ctrl, Alt or a Windows key, either side.
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Key::LeftShift
                | Key::RightShift
                | Key::LeftCtrl
                | Key::RightCtrl
                | Key::LeftAlt
                | Key::RightAlt
                | Key::LWin
                | Key::RWin
        )
    }

    /// The modifier flag a modifier key sets, or [`ModifierKeys::NONE`].
    pub fn modifier_flag(self) -> ModifierKeys {
        match self {
            Key::LeftShift | Key::RightShift => ModifierKeys::SHIFT,
            Key::LeftCtrl | Key::RightCtrl => ModifierKeys::CONTROL,
            Key::LeftAlt | Key::RightAlt => ModifierKeys::ALT,
            Key::LWin | Key::RWin => ModifierKeys::WINDOWS,
            _ => ModifierKeys::NONE,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The modifier keys held, as flags with WPF's values (Alt 1, Control 2, Shift 4,
/// Windows 8).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct ModifierKeys(u8);

impl ModifierKeys {
    pub const NONE: ModifierKeys = ModifierKeys(0);
    pub const ALT: ModifierKeys = ModifierKeys(1);
    pub const CONTROL: ModifierKeys = ModifierKeys(2);
    pub const SHIFT: ModifierKeys = ModifierKeys(4);
    pub const WINDOWS: ModifierKeys = ModifierKeys(8);
    const ALL_BITS: u8 = 0b1111;

    pub const fn from_bits(bits: u8) -> ModifierKeys {
        ModifierKeys(bits & Self::ALL_BITS)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Every flag of `other` is set (WPF `HasFlag`).
    pub const fn contains(self, other: ModifierKeys) -> bool {
        self.0 & other.0 == other.0
    }

    /// Any flag of `other` is set.
    pub const fn intersects(self, other: ModifierKeys) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn union(self, other: ModifierKeys) -> ModifierKeys {
        ModifierKeys(self.0 | other.0)
    }

    pub const fn without(self, other: ModifierKeys) -> ModifierKeys {
        ModifierKeys(self.0 & !other.0)
    }
}

impl fmt::Debug for ModifierKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("None");
        }
        let names = [
            (ModifierKeys::ALT, "Alt"),
            (ModifierKeys::CONTROL, "Control"),
            (ModifierKeys::SHIFT, "Shift"),
            (ModifierKeys::WINDOWS, "Windows"),
        ];
        let parts: Vec<&str> = names
            .iter()
            .filter(|(m, _)| self.contains(*m))
            .map(|&(_, n)| n)
            .collect();
        f.write_str(&parts.join(" | "))
    }
}

impl BitOr for ModifierKeys {
    type Output = ModifierKeys;
    fn bitor(self, rhs: ModifierKeys) -> ModifierKeys {
        self.union(rhs)
    }
}

impl BitOrAssign for ModifierKeys {
    fn bitor_assign(&mut self, rhs: ModifierKeys) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for ModifierKeys {
    type Output = ModifierKeys;
    fn bitand(self, rhs: ModifierKeys) -> ModifierKeys {
        ModifierKeys(self.0 & rhs.0)
    }
}

impl BitAndAssign for ModifierKeys {
    fn bitand_assign(&mut self, rhs: ModifierKeys) {
        self.0 &= rhs.0;
    }
}

impl Not for ModifierKeys {
    type Output = ModifierKeys;
    fn not(self) -> ModifierKeys {
        ModifierKeys(!self.0 & Self::ALL_BITS)
    }
}

/// A mouse button (WPF `MouseButton`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    XButton1,
    XButton2,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_match_wpf() {
        assert_eq!(Key::A as u8, 44);
        assert_eq!(Key::D0 as u8, 34);
        assert_eq!(Key::F1 as u8, 90);
        assert_eq!(Key::OemSemicolon as u8, 140);
        assert_eq!(Key::OemBackslash as u8, 154);
        assert_eq!(Key::DeadCharProcessed as u8, 172);
        assert_eq!(Key::Enter, Key::Return);
        assert_eq!(Key::PageUp, Key::Prior);
    }

    #[test]
    fn names_parse_case_insensitively_with_aliases() {
        assert_eq!(Key::from_name("oemcomma"), Some(Key::OemComma));
        assert_eq!(Key::from_name("Enter"), Some(Key::Return));
        assert_eq!(Key::from_name("Oem1"), Some(Key::OemSemicolon));
        assert_eq!(Key::from_name("NumPad1"), Some(Key::NumPad1));
        assert_eq!(Key::from_name("Nope"), None);
        assert_eq!(Key::from_name(""), None);
    }

    #[test]
    fn offset_walks_the_enum() {
        assert_eq!(Key::A.offset(25), Some(Key::Z));
        assert_eq!(Key::D0.offset(9), Some(Key::D9));
        assert_eq!(Key::None.offset(-1), None);
        assert_eq!(Key::DeadCharProcessed.offset(1), None);
    }

    #[test]
    fn virtual_keys_round_trip() {
        assert_eq!(Key::from_vk(0x41), Key::A);
        assert_eq!(Key::from_vk(0x70), Key::F1);
        assert_eq!(Key::from_vk(0xBC), Key::OemComma);
        assert_eq!(Key::from_vk(0x11), Key::LeftCtrl);
        assert_eq!(Key::from_vk(0x01), Key::None);
        for key in ALL {
            let vk = key.to_vk();
            if vk != 0 {
                assert_eq!(Key::from_vk(vk), key, "{key:?}");
            }
        }
    }

    #[test]
    fn modifier_flags_combine() {
        let m = ModifierKeys::CONTROL | ModifierKeys::SHIFT;
        assert!(m.contains(ModifierKeys::CONTROL));
        assert!(!m.contains(ModifierKeys::ALT));
        assert_eq!(m.without(ModifierKeys::SHIFT), ModifierKeys::CONTROL);
        assert_eq!(format!("{m:?}"), "Control | Shift");
        assert_eq!(Key::RightAlt.modifier_flag(), ModifierKeys::ALT);
    }
}
