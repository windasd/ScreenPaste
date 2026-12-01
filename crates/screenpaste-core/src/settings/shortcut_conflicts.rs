//! Finds keys used twice, for the settings windows' warnings
//! (C# `Settings/ShortcutConflicts.cs`).
//!
//! Among the global hotkeys, between a global hotkey and an in-app key (any context: Windows
//! takes a registered hotkey everywhere), and between two in-app actions of the capture or of
//! a pin that can run at the same time ([`ShortcutContexts`]: Space framing and Space
//! annotating are no clash). Gestures are compared as keys, so "Shift+Ctrl+A" is
//! "Ctrl+Shift+A". Pure, so it is unit tested.
//!
//! [`ShortcutContexts`]: super::shortcut_actions::ShortcutContexts

use super::app_settings::AppSettings;
use super::global_hotkey_table;
use super::shortcut_actions::{ShortcutAction, all};
use super::shortcut_map::ShortcutMap;
use crate::input::key_chord::KeyChord;
use crate::input::shortcut_key::ShortcutKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutConflictKind {
    /// Two global hotkeys: only the first one registers.
    GlobalDuplicate,
    /// A global hotkey on an in-app key: Windows hands it to the hotkey, so the capture and
    /// the pins never see it.
    GlobalTakesInAppKey,
    /// Two in-app actions on one key where both can run: only the first in the key router's
    /// order does.
    InAppDuplicate,
}

/// One key used more than once, and the names of what uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    pub kind: ShortcutConflictKind,
    pub key: String,
    pub names: Vec<String>,
}

/// The global hotkeys' clashes, among themselves and with `in_app`.
///
/// `global`: each global hotkey's name and gesture; blank or unreadable ones take part in
/// nothing. `action_name`: an in-app action's name as the warning shows it.
pub fn global<I, N, G>(
    global: I,
    in_app: &ShortcutMap,
    action_name: &dyn Fn(&ShortcutAction) -> String,
) -> Vec<ShortcutConflict>
where
    I: IntoIterator<Item = (N, G)>,
    N: Into<String>,
    G: AsRef<str>,
{
    group_by_chord(global)
        .into_iter()
        .filter_map(|(chord, names)| {
            let key = ShortcutKey::chord(chord.key, chord.modifiers);
            if names.len() > 1 {
                return Some(ShortcutConflict {
                    kind: ShortcutConflictKind::GlobalDuplicate,
                    key: key.to_string(),
                    names,
                });
            }
            let taken: Vec<String> = all()
                .iter()
                .filter(|a| in_app.for_id(a.id).iter().any(|k| k.collides(key)))
                .map(action_name)
                .collect();
            (!taken.is_empty()).then(|| ShortcutConflict {
                kind: ShortcutConflictKind::GlobalTakesInAppKey,
                key: key.to_string(),
                names: names.into_iter().chain(taken).collect(),
            })
        })
        .collect()
}

/// Two in-app actions on one key in the same area and a shared context, each key named once
/// with every action on it, in table order. `action_name` defaults to the action's id.
pub fn in_app(
    map: &ShortcutMap,
    action_name: Option<&dyn Fn(&ShortcutAction) -> String>,
) -> Vec<ShortcutConflict> {
    let bound: Vec<(&ShortcutAction, ShortcutKey)> = all()
        .iter()
        .flat_map(|a| map.for_id(a.id).iter().map(move |&k| (a, k)))
        .collect();

    let mut clashes: Vec<(String, Vec<&ShortcutAction>)> = Vec::new();
    for (i, &(a, ka)) in bound.iter().enumerate() {
        for &(b, kb) in &bound[i + 1..] {
            let can_clash = a.id != b.id && a.area == b.area && a.contexts.intersects(b.contexts);
            if can_clash && ka.collides(kb) {
                add_clash(&mut clashes, ka.to_string(), a, b);
            }
        }
    }

    let name = |a: &ShortcutAction| action_name.map_or_else(|| a.id.to_owned(), |f| f(a));
    clashes
        .into_iter()
        .map(|(key, actions)| ShortcutConflict {
            kind: ShortcutConflictKind::InAppDuplicate,
            key,
            names: actions.into_iter().map(name).collect(),
        })
        .collect()
}

/// Every clash in `settings`; `label` turns a Loc key into text (`loc::t` in the app) and
/// `action_name` names an in-app action.
pub fn for_settings(
    settings: &AppSettings,
    label: &dyn Fn(&str) -> String,
    action_name: &dyn Fn(&ShortcutAction) -> String,
) -> Vec<ShortcutConflict> {
    let map = ShortcutMap::from_settings(settings);
    let hotkeys = global_hotkey_table::all()
        .iter()
        .map(|h| (label(h.label_key), (h.get)(settings)));
    global(hotkeys, &map, action_name)
        .into_iter()
        .chain(in_app(&map, Some(action_name)))
        .collect()
}

/// The readable gestures grouped by chord, in order of first appearance (C# `GroupBy`).
fn group_by_chord<I, N, G>(global: I) -> Vec<(KeyChord, Vec<String>)>
where
    I: IntoIterator<Item = (N, G)>,
    N: Into<String>,
    G: AsRef<str>,
{
    global
        .into_iter()
        .filter_map(|(name, gesture)| KeyChord::parse(gesture.as_ref()).map(|c| (c, name.into())))
        .fold(Vec::new(), |mut groups, (chord, name)| {
            match groups.iter_mut().find(|(c, _)| *c == chord) {
                Some((_, names)) => names.push(name),
                None => groups.push((chord, vec![name])),
            }
            groups
        })
}

/// Note both actions under `key`, each once, keeping the keys in order of first clash.
fn add_clash<'a>(
    clashes: &mut Vec<(String, Vec<&'a ShortcutAction>)>,
    key: String,
    a: &'a ShortcutAction,
    b: &'a ShortcutAction,
) {
    let index = match clashes.iter().position(|(k, _)| *k == key) {
        Some(index) => index,
        None => {
            clashes.push((key, Vec::new()));
            clashes.len() - 1
        }
    };
    let actions = &mut clashes[index].1;
    for action in [a, b] {
        if !actions.iter().any(|x| x.id == action.id) {
            actions.push(action);
        }
    }
}

/// The conflict tests of C# `GlobalHotkeyTableTests.cs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::global_hotkey_table::{GlobalHotkeyAction, for_action};
    use crate::settings::shortcut_actions::{capture_shortcuts, pin_shortcuts};

    fn id(action: &ShortcutAction) -> String {
        action.id.to_owned()
    }

    fn global_conflicts(hotkeys: &[(&str, &str)]) -> Vec<ShortcutConflict> {
        global(hotkeys.iter().copied(), ShortcutMap::defaults(), &id)
    }

    fn single(conflicts: Vec<ShortcutConflict>) -> ShortcutConflict {
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        conflicts
            .into_iter()
            .next()
            .unwrap_or_else(|| unreachable!())
    }

    fn settings_conflicts(settings: &AppSettings) -> Vec<ShortcutConflict> {
        for_settings(settings, &|key| key.to_owned(), &id)
    }

    #[test]
    fn the_default_settings_have_no_conflicts() {
        assert_eq!(settings_conflicts(&AppSettings::default()), vec![]);
    }

    #[test]
    fn two_global_hotkeys_on_one_gesture_are_a_duplicate_however_they_are_spelt() {
        let conflict = single(global_conflicts(&[
            ("Capture", "Ctrl+Shift+F9"),
            ("Paste", "Shift+Ctrl+F9"),
        ]));

        assert_eq!(conflict.kind, ShortcutConflictKind::GlobalDuplicate);
        assert_eq!(conflict.key, "Ctrl+Shift+F9");
        assert_eq!(conflict.names, ["Capture", "Paste"]);
    }

    #[test]
    fn a_global_hotkey_on_an_in_app_key_takes_it_from_the_capture_and_the_pins() {
        let conflict = single(global_conflicts(&[("Paste", "Ctrl+C")]));

        assert_eq!(conflict.kind, ShortcutConflictKind::GlobalTakesInAppKey);
        assert_eq!(
            conflict.names,
            ["Paste", capture_shortcuts::COPY, pin_shortcuts::COPY]
        );
    }

    #[test]
    fn a_global_hotkey_on_any_in_app_key_is_seen() {
        let rows = [
            ("F5", capture_shortcuts::REFRESH),
            ("Ctrl+W", pin_shortcuts::CLOSE),
            ("R", capture_shortcuts::PREVIOUS_REGION),
            ("Ctrl+Alt+C", capture_shortcuts::COPY_AS_FILE),
        ];
        for (gesture, action) in rows {
            let conflict = single(global_conflicts(&[("Paste", gesture)]));

            assert_eq!(conflict.kind, ShortcutConflictKind::GlobalTakesInAppKey);
            assert!(conflict.names.iter().any(|n| n == action), "{gesture:?}");
        }
    }

    #[test]
    fn unassigned_or_unreadable_gestures_are_left_out() {
        for gesture in ["", " ", "Ctrl+Nope"] {
            assert_eq!(
                global_conflicts(&[("Capture", gesture), ("Paste", gesture)]),
                vec![],
                "{gesture:?}"
            );
        }
    }

    #[test]
    fn for_settings_sees_a_duplicate_global_hotkey() {
        let settings = AppSettings {
            click_through_hotkey: "F3".into(),
            ..AppSettings::default()
        };

        let conflict = single(settings_conflicts(&settings));

        assert_eq!(conflict.kind, ShortcutConflictKind::GlobalDuplicate);
        assert_eq!(
            conflict.names,
            [
                for_action(GlobalHotkeyAction::Paste).label_key,
                for_action(GlobalHotkeyAction::ClickThrough).label_key
            ]
        );
    }

    #[test]
    fn for_settings_sees_a_global_hotkey_on_the_copy_gesture() {
        let settings = AppSettings {
            hide_pins_hotkey: "Ctrl+C".into(),
            ..AppSettings::default()
        };

        let conflict = single(settings_conflicts(&settings));

        assert_eq!(conflict.kind, ShortcutConflictKind::GlobalTakesInAppKey);
    }

    #[test]
    fn for_settings_sees_two_in_app_actions_on_one_key() {
        let mut settings = AppSettings::default();
        settings
            .key_bindings
            .insert(capture_shortcuts::REFRESH.to_owned(), vec!["R".to_owned()]);

        let conflict = single(settings_conflicts(&settings));

        assert_eq!(conflict.kind, ShortcutConflictKind::InAppDuplicate);
        assert_eq!(conflict.key, "R");
        assert_eq!(
            conflict.names,
            [
                capture_shortcuts::PREVIOUS_REGION,
                capture_shortcuts::REFRESH
            ]
        );
    }

    #[test]
    fn one_key_for_two_actions_that_never_run_at_once_is_no_clash() {
        // V copies the size while annotating; Tab toggles detection only while framing.
        let map = ShortcutMap::defaults().with_keys(capture_shortcuts::DETECT_MODE, &["V"]);

        assert_eq!(in_app(&map, None), vec![]);
    }

    #[test]
    fn one_key_in_the_capture_and_on_a_pin_is_no_clash() {
        let map = ShortcutMap::defaults().with_keys(pin_shortcuts::CLOSE, &["R"]);

        assert_eq!(in_app(&map, None), vec![]);
    }

    #[test]
    fn a_digit_and_its_number_pad_twin_clash() {
        let map = ShortcutMap::defaults().with_keys(pin_shortcuts::INVERT, &["NumPad1"]);

        let conflict = single(in_app(&map, None));

        assert_eq!(
            conflict.names,
            [pin_shortcuts::ROTATE_CLOCKWISE, pin_shortcuts::INVERT]
        );
    }
}
