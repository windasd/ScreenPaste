//! What Enter, a double-click or a middle-click inside the chosen area does (Snipaste lets
//! the user choose each one; C# `OutputAction.cs`). Stored in settings.json by name:
//! `EnterAction`, `DoubleClickAction`, `MiddleClickAction`.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OutputAction {
    /// Nothing: the key or click is turned off.
    #[default]
    None,
    Copy,
    Pin,
    /// Ask where to save.
    Save,
    /// Save into the default folder without asking.
    QuickSave,
    CopyAndPin,
}

impl OutputAction {
    /// Every action, in the order the Settings window lists them.
    pub const ALL: [OutputAction; 6] = [
        OutputAction::None,
        OutputAction::Copy,
        OutputAction::Pin,
        OutputAction::Save,
        OutputAction::QuickSave,
        OutputAction::CopyAndPin,
    ];

    /// Read a settings value by name, ignoring case and blanks. Empty or unknown text (a
    /// hand edit, a newer version's value) gives `fallback`. Matched by name only: neither
    /// a number ("2") nor a flags list ("Copy,Pin") is an action.
    pub fn parse(text: &str, fallback: OutputAction) -> OutputAction {
        let name = text.trim();
        if name.is_empty() {
            return fallback;
        }
        Self::ALL
            .into_iter()
            .find(|action| action.token().eq_ignore_ascii_case(name))
            .unwrap_or(fallback)
    }

    /// The settings value [`OutputAction::parse`] reads back.
    pub fn token(self) -> &'static str {
        match self {
            OutputAction::None => "None",
            OutputAction::Copy => "Copy",
            OutputAction::Pin => "Pin",
            OutputAction::Save => "Save",
            OutputAction::QuickSave => "QuickSave",
            OutputAction::CopyAndPin => "CopyAndPin",
        }
    }
}

impl fmt::Display for OutputAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.token())
    }
}

/// The area's size as V copies it: "800x600".
pub fn size_text(width: i32, height: i32) -> String {
    format!("{width}x{height}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::app_settings::AppSettings;

    // Ported from OutputActionTests.cs. C# null rows have no &str equivalent; the empty and
    // blank rows cover them.

    // ------------------------------------------------------------ parse ---

    #[test]
    fn parse_reads_every_action_ignoring_case_and_blanks() {
        for (text, expected) in [
            ("Copy", OutputAction::Copy),
            ("copy", OutputAction::Copy),
            ("PIN", OutputAction::Pin),
            ("Save", OutputAction::Save),
            ("quicksave", OutputAction::QuickSave),
            ("CopyAndPin", OutputAction::CopyAndPin),
            ("  Pin  ", OutputAction::Pin),
        ] {
            assert_eq!(
                OutputAction::parse(text, OutputAction::None),
                expected,
                "{text:?}"
            );
        }
    }

    #[test]
    fn parse_empty_or_unknown_text_falls_back_to_the_default() {
        for text in [
            "", "   ", "Print",    // not an action this setting offers
            "2",        // Enum.TryParse would take a number
            "Copy,Pin", // ... or a flags list
        ] {
            assert_eq!(
                OutputAction::parse(text, OutputAction::Pin),
                OutputAction::Pin,
                "{text:?}"
            );
        }
    }

    #[test]
    fn parse_none_turns_the_action_off_whatever_the_default() {
        for text in ["None", "none"] {
            assert_eq!(
                OutputAction::parse(text, OutputAction::Copy),
                OutputAction::None
            );
        }
    }

    #[test]
    fn token_round_trips_through_parse() {
        for action in OutputAction::ALL {
            // Arrange: a default that differs, so a failed parse cannot pass by accident.
            let fallback = if action == OutputAction::Copy {
                OutputAction::Pin
            } else {
                OutputAction::Copy
            };

            // Act
            let token = action.token();

            // Assert
            assert_eq!(token, format!("{action:?}"));
            assert_eq!(OutputAction::parse(token, fallback), action);
        }
    }

    #[test]
    fn all_lists_every_action_once_none_first() {
        // An exhaustive match: adding a variant without listing it here fails to compile.
        let index = |a: OutputAction| match a {
            OutputAction::None => 0,
            OutputAction::Copy => 1,
            OutputAction::Pin => 2,
            OutputAction::Save => 3,
            OutputAction::QuickSave => 4,
            OutputAction::CopyAndPin => 5,
        };
        let mut seen = [false; 6];
        for action in OutputAction::ALL {
            assert!(!seen[index(action)], "{action} listed twice");
            seen[index(action)] = true;
        }
        assert!(seen.iter().all(|s| *s));
        assert_eq!(OutputAction::ALL[0], OutputAction::None);
    }

    // ------------------------------------------------------------ defaults ---

    #[test]
    fn defaults_follow_snipaste_enter_and_double_click_copy_middle_click_pins() {
        let settings = AppSettings::default();

        let parse = |text: &str| OutputAction::parse(text, OutputAction::None);
        assert_eq!(parse(&settings.enter_action), OutputAction::Copy);
        assert_eq!(parse(&settings.double_click_action), OutputAction::Copy);
        assert_eq!(parse(&settings.middle_click_action), OutputAction::Pin);
    }

    // ------------------------------------------------------------ size text ---

    #[test]
    fn size_text_is_width_by_height_with_no_spaces_or_separators() {
        for (width, height, expected) in [
            (800, 600, "800x600"),
            (1, 1, "1x1"),
            (3840, 2160, "3840x2160"),
        ] {
            assert_eq!(size_text(width, height), expected);
        }
    }
}
