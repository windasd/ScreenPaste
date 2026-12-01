//! Every global hotkey as one table (C# `Settings/GlobalHotkeyTable.cs`).

use super::app_settings::AppSettings;
use crate::input::hotkey_gesture::{self, Win32Hotkey};

/// What a global hotkey does (the app runs it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlobalHotkeyAction {
    /// F1: snip
    Capture,
    /// F2: record a region, or stop
    Record,
    /// Ctrl+F1: snip, and the chosen area goes straight to the clipboard
    SnipAndCopy,
    /// Shift+F1: a dialog sets the area and a delay
    CustomSnip,
    /// F3: pin the clipboard, or bring back the pins closed last
    Paste,
    /// Shift+F3: hide every pin, or show them again
    HidePins,
    /// the pin under the cursor lets clicks through, or no longer does
    ClickThrough,

    // ---- More snip modes (unassigned by default)
    SnipAndPin,
    SnipCopyAndPin,
    /// copy the area of the last snip again, at once
    LastAreaCopy,
    /// copy the whole screen, at once
    FullScreenCopy,
    /// snip with the foreground window's area chosen
    ActiveWindow,
    /// snip with the monitor under the cursor chosen
    ActiveScreen,
    /// snip after `AppSettings::snip_delay_seconds`
    DelayedSnip,
    /// forget the last areas (R) and the snip history (, .)
    ClearSnipHistory,
}

impl GlobalHotkeyAction {
    pub const ALL: [GlobalHotkeyAction; 15] = [
        GlobalHotkeyAction::Capture,
        GlobalHotkeyAction::Record,
        GlobalHotkeyAction::SnipAndCopy,
        GlobalHotkeyAction::CustomSnip,
        GlobalHotkeyAction::Paste,
        GlobalHotkeyAction::HidePins,
        GlobalHotkeyAction::ClickThrough,
        GlobalHotkeyAction::SnipAndPin,
        GlobalHotkeyAction::SnipCopyAndPin,
        GlobalHotkeyAction::LastAreaCopy,
        GlobalHotkeyAction::FullScreenCopy,
        GlobalHotkeyAction::ActiveWindow,
        GlobalHotkeyAction::ActiveScreen,
        GlobalHotkeyAction::DelayedSnip,
        GlobalHotkeyAction::ClearSnipHistory,
    ];
}

/// One global hotkey: its RegisterHotKey id, what it does, its label (a Loc key), whether
/// the settings window lists it under "More hotkeys", and the settings property holding its
/// gesture ("" leaves it unassigned).
#[derive(Debug, Clone, Copy)]
pub struct GlobalHotkey {
    pub id: i32,
    pub action: GlobalHotkeyAction,
    pub label_key: &'static str,
    pub is_extra: bool,
    pub get: fn(&AppSettings) -> &str,
    pub set: fn(&mut AppSettings, String),
}

/// An assigned global hotkey and what RegisterHotKey takes for it; `win32` is `None` when the
/// gesture cannot be registered (the app reports it as failed).
#[derive(Debug, Clone)]
pub struct GlobalHotkeyBinding {
    pub hotkey: &'static GlobalHotkey,
    pub gesture: String,
    pub win32: Option<Win32Hotkey>,
}

const fn row(
    id: i32,
    action: GlobalHotkeyAction,
    label_key: &'static str,
    is_extra: bool,
    get: fn(&AppSettings) -> &str,
    set: fn(&mut AppSettings, String),
) -> GlobalHotkey {
    GlobalHotkey {
        id,
        action,
        label_key,
        is_extra,
        get,
        set,
    }
}

use GlobalHotkeyAction as A;

static ALL: [GlobalHotkey; 15] = [
    row(
        0xB001,
        A::Capture,
        "set.capture",
        false,
        |s| &s.capture_hotkey,
        |s, v| s.capture_hotkey = v,
    ),
    row(
        0xB002,
        A::Record,
        "set.record",
        false,
        |s| &s.record_hotkey,
        |s, v| s.record_hotkey = v,
    ),
    row(
        0xB003,
        A::SnipAndCopy,
        "set.snipCopy",
        false,
        |s| &s.snip_and_copy_hotkey,
        |s, v| s.snip_and_copy_hotkey = v,
    ),
    row(
        0xB004,
        A::CustomSnip,
        "set.customSnip",
        false,
        |s| &s.custom_snip_hotkey,
        |s, v| s.custom_snip_hotkey = v,
    ),
    row(
        0xB005,
        A::Paste,
        "set.paste",
        false,
        |s| &s.paste_hotkey,
        |s, v| s.paste_hotkey = v,
    ),
    row(
        0xB006,
        A::HidePins,
        "set.hidePins",
        false,
        |s| &s.hide_pins_hotkey,
        |s, v| s.hide_pins_hotkey = v,
    ),
    row(
        0xB007,
        A::ClickThrough,
        "set.clickThrough",
        false,
        |s| &s.click_through_hotkey,
        |s, v| s.click_through_hotkey = v,
    ),
    row(
        0xB008,
        A::SnipAndPin,
        "set.snipPin",
        true,
        |s| &s.snip_and_pin_hotkey,
        |s, v| s.snip_and_pin_hotkey = v,
    ),
    row(
        0xB009,
        A::SnipCopyAndPin,
        "set.snipCopyPin",
        true,
        |s| &s.snip_copy_and_pin_hotkey,
        |s, v| s.snip_copy_and_pin_hotkey = v,
    ),
    row(
        0xB00A,
        A::LastAreaCopy,
        "set.lastAreaCopy",
        true,
        |s| &s.last_area_copy_hotkey,
        |s, v| s.last_area_copy_hotkey = v,
    ),
    row(
        0xB00B,
        A::FullScreenCopy,
        "set.fullScreenCopy",
        true,
        |s| &s.full_screen_copy_hotkey,
        |s, v| s.full_screen_copy_hotkey = v,
    ),
    row(
        0xB00C,
        A::ActiveWindow,
        "set.activeWindow",
        true,
        |s| &s.active_window_hotkey,
        |s, v| s.active_window_hotkey = v,
    ),
    row(
        0xB00D,
        A::ActiveScreen,
        "set.activeScreen",
        true,
        |s| &s.active_screen_hotkey,
        |s, v| s.active_screen_hotkey = v,
    ),
    row(
        0xB00E,
        A::DelayedSnip,
        "set.delayedSnip",
        true,
        |s| &s.delayed_snip_hotkey,
        |s, v| s.delayed_snip_hotkey = v,
    ),
    row(
        0xB00F,
        A::ClearSnipHistory,
        "set.clearSnipHistory",
        true,
        |s| &s.clear_snip_history_hotkey,
        |s, v| s.clear_snip_history_hotkey = v,
    ),
];

/// Every global hotkey as one table, so the app registers them in one loop and the settings
/// window lists them from it. Each is registered on its own: one that fails (taken by another
/// app) leaves the others working.
pub fn all() -> &'static [GlobalHotkey] {
    &ALL
}

/// The row of `action` (every action has one).
pub fn for_action(action: GlobalHotkeyAction) -> &'static GlobalHotkey {
    ALL.iter()
        .find(|h| h.action == action)
        .expect("every GlobalHotkeyAction has a row in the table")
}

pub fn by_id(id: i32) -> Option<&'static GlobalHotkey> {
    ALL.iter().find(|h| h.id == id)
}

/// The assigned hotkeys in table order, with what RegisterHotKey takes for each. A blank
/// gesture is unassigned and left out, and so is the capture hotkey while the tray has it
/// switched off (`AppSettings::capture_hotkey_enabled`).
pub fn bindings(settings: &AppSettings) -> Vec<GlobalHotkeyBinding> {
    ALL.iter()
        .filter(|h| h.action != GlobalHotkeyAction::Capture || settings.capture_hotkey_enabled)
        .map(|h| (h, (h.get)(settings).trim()))
        .filter(|(_, gesture)| !gesture.is_empty())
        .map(|(hotkey, gesture)| GlobalHotkeyBinding {
            hotkey,
            gesture: gesture.to_owned(),
            win32: hotkey_gesture::to_win32(gesture),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const VK_F1: u32 = 0x70;
    const VK_F3: u32 = 0x72;

    fn single_binding(settings: &AppSettings, action: GlobalHotkeyAction) -> GlobalHotkeyBinding {
        let matching: Vec<GlobalHotkeyBinding> = bindings(settings)
            .into_iter()
            .filter(|b| b.hotkey.action == action)
            .collect();
        assert_eq!(matching.len(), 1, "{action:?}");
        matching[0].clone()
    }

    // ---------------------------------------------------------------- the table ---

    #[test]
    fn every_row_has_its_own_id() {
        let ids: HashSet<i32> = all().iter().map(|h| h.id).collect();

        assert_eq!(ids.len(), all().len());
    }

    #[test]
    fn every_action_has_exactly_one_row() {
        let actions: Vec<GlobalHotkeyAction> = all().iter().map(|h| h.action).collect();
        let distinct: HashSet<GlobalHotkeyAction> = actions.iter().copied().collect();

        assert_eq!(actions.len(), GlobalHotkeyAction::ALL.len());
        assert_eq!(distinct.len(), actions.len());
    }

    #[test]
    fn the_capture_and_record_ids_stay_as_they_were() {
        assert_eq!(for_action(GlobalHotkeyAction::Capture).id, 0xB001);
        assert_eq!(for_action(GlobalHotkeyAction::Record).id, 0xB002);
        assert_eq!(for_action(GlobalHotkeyAction::SnipAndCopy).id, 0xB003);
    }

    #[test]
    fn by_id_finds_the_row_or_nothing() {
        let paste_id = for_action(GlobalHotkeyAction::Paste).id;

        assert_eq!(
            by_id(paste_id).map(|h| h.action),
            Some(GlobalHotkeyAction::Paste)
        );
        assert!(by_id(0x1234).is_none());
    }

    #[test]
    fn defaults_are_snipastes_and_the_extra_modes_start_unassigned() {
        use GlobalHotkeyAction as A;
        let rows = [
            (A::Capture, "F1"),
            (A::Record, "F2"),
            (A::SnipAndCopy, "Ctrl+F1"),
            (A::CustomSnip, "Shift+F1"),
            (A::Paste, "F3"),
            (A::HidePins, "Shift+F3"),
            (A::ClickThrough, ""),
            (A::SnipAndPin, ""),
            (A::SnipCopyAndPin, ""),
            (A::LastAreaCopy, ""),
            (A::FullScreenCopy, ""),
            (A::ActiveWindow, ""),
            (A::ActiveScreen, ""),
            (A::DelayedSnip, ""),
            (A::ClearSnipHistory, ""),
        ];
        let settings = AppSettings::default();
        for (action, expected) in rows {
            assert_eq!((for_action(action).get)(&settings), expected, "{action:?}");
        }
    }

    #[test]
    fn every_row_reads_back_what_it_writes() {
        let mut settings = AppSettings::default();
        for hotkey in all() {
            let gesture = format!("Ctrl+Alt+F{}", hotkey.id - 0xB000);
            (hotkey.set)(&mut settings, gesture.clone());

            assert_eq!((hotkey.get)(&settings), gesture);
        }
    }

    #[test]
    fn the_extra_modes_go_in_the_more_section() {
        assert!(!for_action(GlobalHotkeyAction::Paste).is_extra);
        assert!(!for_action(GlobalHotkeyAction::ClickThrough).is_extra);
        assert!(for_action(GlobalHotkeyAction::FullScreenCopy).is_extra);
        assert!(for_action(GlobalHotkeyAction::ClearSnipHistory).is_extra);
    }

    // ---------------------------------------------------------------- bindings ---

    #[test]
    fn bindings_skip_every_unassigned_row() {
        use GlobalHotkeyAction as A;
        let actions: Vec<GlobalHotkeyAction> = bindings(&AppSettings::default())
            .iter()
            .map(|b| b.hotkey.action)
            .collect();

        assert_eq!(
            actions,
            [
                A::Capture,
                A::Record,
                A::SnipAndCopy,
                A::CustomSnip,
                A::Paste,
                A::HidePins
            ]
        );
    }

    #[test]
    fn the_capture_hotkey_is_switched_on_by_default() {
        assert!(AppSettings::default().capture_hotkey_enabled);
    }

    #[test]
    fn bindings_leave_out_the_capture_hotkey_while_the_tray_switched_it_off() {
        let settings = AppSettings {
            capture_hotkey_enabled: false,
            ..AppSettings::default()
        };

        let actions: Vec<GlobalHotkeyAction> = bindings(&settings)
            .iter()
            .map(|b| b.hotkey.action)
            .collect();

        assert!(!actions.contains(&GlobalHotkeyAction::Capture));
        assert!(actions.contains(&GlobalHotkeyAction::SnipAndCopy)); // only the capture hotkey is let go
        assert!(actions.contains(&GlobalHotkeyAction::Paste));
    }

    #[test]
    fn bindings_treat_a_blank_gesture_as_unassigned() {
        for gesture in ["", "   "] {
            let settings = AppSettings {
                paste_hotkey: gesture.into(),
                ..AppSettings::default()
            };

            assert!(
                !bindings(&settings)
                    .iter()
                    .any(|b| b.hotkey.action == GlobalHotkeyAction::Paste),
                "{gesture:?}"
            );
        }
    }

    #[test]
    fn bindings_convert_the_gesture_for_register_hot_key() {
        let settings = AppSettings::default();
        let win32 = |action| single_binding(&settings, action).win32;
        let hotkey = |modifiers, virtual_key| {
            Some(Win32Hotkey {
                modifiers,
                virtual_key,
            })
        };

        assert_eq!(win32(GlobalHotkeyAction::Paste), hotkey(0, VK_F3));
        assert_eq!(
            win32(GlobalHotkeyAction::HidePins),
            hotkey(MOD_SHIFT, VK_F3)
        );
        assert_eq!(
            win32(GlobalHotkeyAction::SnipAndCopy),
            hotkey(MOD_CONTROL, VK_F1)
        );
    }

    #[test]
    fn bindings_keep_an_invalid_gesture_without_win32_so_it_can_be_reported() {
        let settings = AppSettings {
            click_through_hotkey: "Ctrl+Nope".into(),
            ..AppSettings::default()
        };

        let binding = single_binding(&settings, GlobalHotkeyAction::ClickThrough);

        assert_eq!(binding.win32, None);
        assert_eq!(binding.gesture, "Ctrl+Nope");
    }

    #[test]
    fn bindings_trim_the_gesture() {
        let settings = AppSettings {
            click_through_hotkey: "  Ctrl+F4 ".into(),
            ..AppSettings::default()
        };

        let binding = single_binding(&settings, GlobalHotkeyAction::ClickThrough);

        assert_eq!(binding.gesture, "Ctrl+F4");
    }
}
