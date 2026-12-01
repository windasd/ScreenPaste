//! Port of `src/ScreenPaste/Output/PinDoubleClickAction.cs`.

use std::fmt;

use crate::input::key::ModifierKeys;

/// What a double-click on a pin does. Stored in settings.json by name:
/// PinDoubleClickAction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinDoubleClickAction {
    /// Close the pin, recoverably (Snipaste's default).
    Close,
    /// Into thumbnail mode, or back out of it, as Shift+double-click does.
    Thumbnail,
    /// Nothing: double-clicks only drag.
    None,
}

impl PinDoubleClickAction {
    /// Every action, in the order the Settings window offers them.
    pub const ALL: [PinDoubleClickAction; 3] = [
        PinDoubleClickAction::Close,
        PinDoubleClickAction::Thumbnail,
        PinDoubleClickAction::None,
    ];

    /// Read a settings value by name, ignoring case and blanks. Empty, missing or unknown
    /// text (a hand edit, a newer version's value) closes, the default.
    pub fn parse<'a>(text: impl Into<Option<&'a str>>) -> PinDoubleClickAction {
        // Matched by name only: "1" or "Close,None" are not names.
        let Some(name) = text.into().map(str::trim).filter(|t| !t.is_empty()) else {
            return PinDoubleClickAction::Close;
        };
        Self::ALL
            .into_iter()
            .find(|action| action.to_token().eq_ignore_ascii_case(name))
            .unwrap_or(PinDoubleClickAction::Close)
    }

    /// The settings value [`parse`](Self::parse) reads back.
    pub fn to_token(self) -> &'static str {
        match self {
            PinDoubleClickAction::Close => "Close",
            PinDoubleClickAction::Thumbnail => "Thumbnail",
            PinDoubleClickAction::None => "None",
        }
    }

    /// What a double-click with `modifiers` held does: a plain one does what the setting
    /// (`self`) says, Shift always toggles the thumbnail, and with any other modifier it is
    /// no double-click (Ctrl picks pins click by click; the rest drag).
    pub fn for_click(self, modifiers: ModifierKeys) -> PinDoubleClickAction {
        if modifiers == ModifierKeys::NONE {
            self
        } else if modifiers == ModifierKeys::SHIFT {
            PinDoubleClickAction::Thumbnail
        } else {
            PinDoubleClickAction::None
        }
    }
}

impl fmt::Display for PinDoubleClickAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.to_token())
    }
}

#[cfg(test)]
mod tests {
    //! What a double-click on a pin does (AppSettings.PinDoubleClickAction): Snipaste closes
    //! the pin, which can then be brought back; it can instead toggle the thumbnail, or be
    //! turned off. Read by name, so a hand edit or a newer version's value falls back to
    //! closing. Shift+double-click always toggles the thumbnail, and with any other modifier
    //! the clicks are not a double-click at all.

    use super::*;
    use crate::settings::app_settings::AppSettings;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
    const ALT: ModifierKeys = ModifierKeys::ALT;

    #[test]
    fn parse_reads_the_setting_by_name() {
        for (text, expected) in [
            ("Close", PinDoubleClickAction::Close),
            ("close", PinDoubleClickAction::Close),
            ("Thumbnail", PinDoubleClickAction::Thumbnail),
            (" thumbnail ", PinDoubleClickAction::Thumbnail),
            ("None", PinDoubleClickAction::None),
            (" NONE ", PinDoubleClickAction::None),
        ] {
            assert_eq!(expected, PinDoubleClickAction::parse(text), "{text:?}");
        }
    }

    #[test]
    fn parse_empty_or_unknown_text_closes() {
        for text in [
            None,
            Some(""),
            Some("   "),
            Some("Explode"),
            Some("1"),
            Some("Close,None"),
        ] {
            assert_eq!(
                PinDoubleClickAction::Close,
                PinDoubleClickAction::parse(text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn to_token_reads_back_as_the_same_action() {
        for action in PinDoubleClickAction::ALL {
            assert_eq!(action, PinDoubleClickAction::parse(action.to_token()));
        }
    }

    #[test]
    fn all_offers_every_action_close_first() {
        assert_eq!(
            [
                PinDoubleClickAction::Close,
                PinDoubleClickAction::Thumbnail,
                PinDoubleClickAction::None
            ],
            PinDoubleClickAction::ALL
        );
    }

    #[test]
    fn a_plain_double_click_does_what_the_setting_says() {
        for setting in PinDoubleClickAction::ALL {
            assert_eq!(setting, setting.for_click(NONE));
        }
    }

    #[test]
    fn a_shift_double_click_always_toggles_the_thumbnail() {
        for setting in PinDoubleClickAction::ALL {
            assert_eq!(PinDoubleClickAction::Thumbnail, setting.for_click(SHIFT));
        }
    }

    #[test]
    fn a_double_click_with_any_other_modifier_does_nothing_as_a_double_click() {
        for modifiers in [CTRL, ALT, CTRL | SHIFT, ALT | SHIFT] {
            assert_eq!(
                PinDoubleClickAction::None,
                PinDoubleClickAction::Close.for_click(modifiers)
            );
            assert_eq!(
                PinDoubleClickAction::None,
                PinDoubleClickAction::Thumbnail.for_click(modifiers)
            );
        }
    }

    #[test]
    fn by_default_a_double_click_closes_the_pin_and_the_tip_is_still_to_come() {
        let settings = AppSettings::default();

        assert_eq!(
            PinDoubleClickAction::Close,
            PinDoubleClickAction::parse(settings.pin_double_click_action.as_str())
        );
        assert!(!settings.pin_double_click_tip_shown);
    }

    #[test]
    fn by_default_the_wheel_zooms_around_the_cursor() {
        assert!(AppSettings::default().pin_zoom_at_cursor);
    }

    #[test]
    fn by_default_one_closed_pin_can_be_brought_back_and_esc_elsewhere_closes_all_pins() {
        let settings = AppSettings::default();

        assert_eq!(1, settings.max_recoverable_closed_pins);
        assert!(settings.pin_global_esc_closes_all);
    }
}
