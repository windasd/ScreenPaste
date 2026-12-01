//! The keys of every in-app action as the user has them (C# `Settings/ShortcutMap.cs`).

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use super::app_settings::AppSettings;
use super::shortcut_actions::{ShortcutAction, all, by_id};
use crate::input::key_chord::KeyChord;
use crate::input::shortcut_key::{KeyInput, ShortcutKey, ShortcutKeyKind};

/// The keys of every in-app action ([`super::shortcut_actions`]) as the user has them: the
/// defaults, with the lists settings.json holds in `AppSettings::key_bindings` in their
/// place. An action with no list there but an old single-gesture setting (CopyHotkey ...) has
/// that gesture in place of its first default, so settings written before every key was
/// rebindable keep their meaning. Immutable and pure, so it is unit tested; the key routers
/// ask it whether a key event is an action's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutMap {
    keys: HashMap<String, Vec<ShortcutKey>>,
}

impl ShortcutMap {
    /// Every action on its default keys.
    pub fn defaults() -> &'static ShortcutMap {
        static DEFAULTS: OnceLock<ShortcutMap> = OnceLock::new();
        DEFAULTS.get_or_init(|| ShortcutMap {
            keys: all()
                .iter()
                .map(|a| (a.id.to_owned(), a.default_keys().to_vec()))
                .collect(),
        })
    }

    pub fn from_settings(settings: &AppSettings) -> ShortcutMap {
        ShortcutMap {
            keys: all()
                .iter()
                .map(|a| {
                    let keys = keys_for(a, settings, &settings.key_bindings);
                    (a.id.to_owned(), keys)
                })
                .collect(),
        }
    }

    /// The keys of `id`; none for an unbound or unknown action (C# `For`).
    pub fn for_id(&self, id: &str) -> &[ShortcutKey] {
        self.keys.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn matches(&self, id: &str, input: &KeyInput) -> bool {
        self.for_id(id).iter().any(|key| key.matches(input))
    }

    /// A copy with `id` bound to `keys` (none: unbound), each key once.
    pub fn with(&self, id: &str, keys: impl IntoIterator<Item = ShortcutKey>) -> ShortcutMap {
        let mut copy = self.keys.clone();
        copy.insert(id.to_owned(), distinct(keys));
        ShortcutMap { keys: copy }
    }

    /// [`ShortcutMap::with`] from settings-style text, unreadable keys skipped.
    pub fn with_keys(&self, id: &str, keys: &[&str]) -> ShortcutMap {
        self.with(id, keys.iter().copied().filter_map(ShortcutKey::parse))
    }

    /// "Ctrl+C / Ctrl+Insert" for a tooltip or a menu; "" when unbound.
    pub fn label(&self, id: &str) -> String {
        self.label_with(id, &|key| key.to_string())
    }

    /// [`ShortcutMap::label`] with `describe` turning one key into text (the settings window
    /// spells out taps).
    pub fn label_with(&self, id: &str, describe: &dyn Fn(ShortcutKey) -> String) -> String {
        self.for_id(id)
            .iter()
            .map(|&key| describe(key))
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// Keep the old single-gesture settings in step with the capture's first chord (the
    /// recording editor still reads them), then write into settings.json's list every action
    /// that reading the file back would otherwise get wrong: one changed from its defaults, or
    /// a pin output whose old gesture the capture's change just moved. Anything taken back to
    /// the default is forgotten; lists of actions this version does not know (a newer one
    /// wrote them) are kept.
    pub fn save_to(&self, settings: &mut AppSettings) {
        for action in all() {
            if let Some(set) = action.legacy_set {
                set(settings, first_chord(self.for_id(action.id)));
            }
        }

        let none = BTreeMap::new();
        let unknown = settings
            .key_bindings
            .iter()
            .filter(|(id, _)| by_id(id).is_none())
            .map(|(id, keys)| (id.clone(), keys.clone()));
        let changed = all().iter().filter_map(|action| {
            let keys = self.for_id(action.id);
            (keys != keys_for(action, settings, &none).as_slice()).then(|| {
                let text = keys.iter().map(ToString::to_string).collect();
                (action.id.to_owned(), text)
            })
        });
        let key_bindings: BTreeMap<String, Vec<String>> = unknown.chain(changed).collect();
        settings.key_bindings = key_bindings;
    }
}

/// The first chord of `keys` as settings text, or "" when it has none.
fn first_chord(keys: &[ShortcutKey]) -> String {
    keys.iter()
        .find(|key| key.kind() == ShortcutKeyKind::Chord)
        .map_or_else(String::new, ToString::to_string)
}

/// `keys` in order, each once (C# `Distinct`).
fn distinct(keys: impl IntoIterator<Item = ShortcutKey>) -> Vec<ShortcutKey> {
    keys.into_iter().fold(Vec::new(), |mut kept, key| {
        if !kept.contains(&key) {
            kept.push(key);
        }
        kept
    })
}

fn keys_for(
    action: &ShortcutAction,
    settings: &AppSettings,
    stored: &BTreeMap<String, Vec<String>>,
) -> Vec<ShortcutKey> {
    if let Some(list) = stored.get(action.id) {
        return distinct(
            list.iter()
                .map(String::as_str)
                .filter_map(ShortcutKey::parse),
        );
    }
    let Some(get) = action.legacy_get else {
        return action.default_keys().to_vec();
    };

    // The old gesture (read as it always was: a bare letter stays unbound) stands in for the
    // first default; the others (Ctrl+Insert for Copy) stay.
    let rest = action.default_keys().iter().skip(1).copied();
    let legacy = KeyChord::parse_gesture(get(settings))
        .map(|chord| ShortcutKey::chord(chord.key, chord.modifiers));
    distinct(legacy.into_iter().chain(rest))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::editor::tool_kind::ToolKind;
    use crate::editor::tool_shortcuts::SNIPASTE_LAYOUT;
    use crate::input::key::{Key, ModifierKeys};
    use crate::settings::shortcut_actions::{ShortcutContexts, capture_shortcuts, pin_shortcuts};
    use crate::settings::shortcut_conflicts;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const ALT: ModifierKeys = ModifierKeys::ALT;

    fn settings_with(id: &str, keys: &[&str]) -> AppSettings {
        let mut settings = AppSettings::default();
        settings
            .key_bindings
            .insert(id.to_owned(), keys.iter().map(|k| k.to_string()).collect());
        settings
    }

    // ---- the table ----

    #[test]
    fn every_action_id_is_unique() {
        let ids: HashSet<&str> = all().iter().map(|a| a.id).collect();

        assert_eq!(ids.len(), all().len());
    }

    #[test]
    fn every_action_has_a_label_a_group_and_a_context() {
        for a in all() {
            assert!(!a.label_key.trim().is_empty(), "{}", a.id);
            assert!(!a.group.trim().is_empty(), "{}", a.id);
            assert_ne!(a.contexts, ShortcutContexts::NONE, "{}", a.id);
        }
    }

    #[test]
    fn every_default_key_parses_and_round_trips() {
        for text in all().iter().flat_map(|a| &a.defaults) {
            let key = ShortcutKey::parse(text);
            assert_eq!(key.map(|k| k.to_string()).as_deref(), Some(text.as_str()));
        }
    }

    #[test]
    fn the_defaults_have_no_clash() {
        assert_eq!(
            shortcut_conflicts::in_app(ShortcutMap::defaults(), None),
            vec![]
        );
    }

    #[test]
    fn every_tool_of_the_toolbar_has_an_action() {
        let tools: HashSet<ToolKind> = all().iter().filter_map(|a| a.tool).collect();
        let layout: HashSet<ToolKind> = SNIPASTE_LAYOUT
            .into_iter()
            .filter(|&t| t != ToolKind::None)
            .collect();

        assert_eq!(tools, layout);
    }

    #[test]
    fn the_tool_keys_follow_snipastes_meaning() {
        use capture_shortcuts as cs;
        let rows: [(&str, ToolKind, &[&str]); 10] = [
            (cs::TOOL_SHAPE, ToolKind::Shape, &["Ctrl+1"]),
            (cs::TOOL_LINE, ToolKind::Line, &["Ctrl+2"]),
            (cs::TOOL_MARKER, ToolKind::MarkerPen, &["B", "Ctrl+3"]),
            (cs::TOOL_HIGHLIGHTER, ToolKind::Highlighter, &["Ctrl+4"]),
            (cs::TOOL_BLUR, ToolKind::Blur, &["M", "Ctrl+5"]),
            (cs::TOOL_TEXT, ToolKind::Text, &["T", "Ctrl+6"]),
            (cs::TOOL_NUMBER, ToolKind::Number, &["Ctrl+7"]),
            (cs::TOOL_MAGNIFY, ToolKind::Magnify, &["Ctrl+8"]),
            (cs::TOOL_ERASER, ToolKind::Eraser, &["E", "Ctrl+9"]),
            (cs::TOOL_STICKER, ToolKind::Sticker, &["Ctrl+0"]),
        ];
        for (id, tool, keys) in rows {
            let action = by_id(id).unwrap_or_else(|| panic!("{id} is in the table"));

            assert_eq!(action.tool, Some(tool));
            assert_eq!(action.defaults, keys);
            assert_eq!(cs::for_tool(tool), Some(id));
        }
    }

    #[test]
    fn a_directional_action_tells_its_direction_by_its_default_key() {
        let rows = [
            (capture_shortcuts::MOVE_UP, Key::Up, NONE),
            (capture_shortcuts::GROW_LEFT, Key::Left, CTRL),
            (
                capture_shortcuts::SHRINK_DOWN,
                Key::Down,
                ModifierKeys::SHIFT,
            ),
            (capture_shortcuts::NUDGE_RIGHT, Key::D, NONE),
            (pin_shortcuts::MOVE_DOWN, Key::Down, NONE),
            (pin_shortcuts::NUDGE_UP, Key::W, NONE),
        ];
        for (id, key, modifiers) in rows {
            assert_eq!(
                by_id(id).and_then(|a| a.canonical),
                Some(KeyChord::new(key, modifiers)),
                "{id}"
            );
        }
    }

    // ---- reading the settings ----

    #[test]
    fn a_settings_file_with_nothing_changed_gives_the_defaults() {
        let map = ShortcutMap::from_settings(&AppSettings::default());

        for a in all() {
            assert_eq!(
                map.for_id(a.id),
                ShortcutMap::defaults().for_id(a.id),
                "{}",
                a.id
            );
        }
        assert_eq!(
            map.for_id(capture_shortcuts::COPY),
            [
                ShortcutKey::chord(Key::C, CTRL),
                ShortcutKey::chord(Key::Insert, CTRL)
            ]
        );
    }

    #[test]
    fn a_changed_action_reads_its_keys() {
        let settings = settings_with(capture_shortcuts::PREVIOUS_REGION, &["Q", "Ctrl+Alt+R"]);

        let map = ShortcutMap::from_settings(&settings);

        assert_eq!(
            map.for_id(capture_shortcuts::PREVIOUS_REGION),
            [
                ShortcutKey::chord(Key::Q, NONE),
                ShortcutKey::chord(Key::R, CTRL | ALT)
            ]
        );
    }

    #[test]
    fn an_empty_list_unbinds_the_action() {
        let settings = settings_with(pin_shortcuts::ROTATE_CLOCKWISE, &[]);

        let map = ShortcutMap::from_settings(&settings);

        assert!(map.for_id(pin_shortcuts::ROTATE_CLOCKWISE).is_empty());
    }

    #[test]
    fn an_unreadable_key_is_skipped_and_a_twice_listed_one_kept_once() {
        let settings = settings_with(capture_shortcuts::REFRESH, &["Ctrl+Nope", "F6", "F6"]);

        let map = ShortcutMap::from_settings(&settings);

        assert_eq!(
            map.for_id(capture_shortcuts::REFRESH),
            [ShortcutKey::chord(Key::F6, NONE)]
        );
    }

    #[test]
    fn an_unknown_action_in_the_file_is_ignored() {
        let settings = settings_with("capture.noSuchThing", &["F9"]);

        assert!(
            ShortcutMap::from_settings(&settings)
                .for_id("capture.noSuchThing")
                .is_empty()
        );
    }

    #[test]
    fn an_old_copy_gesture_replaces_the_first_default_in_the_capture_and_on_pins() {
        let settings = AppSettings {
            copy_hotkey: "Ctrl+Alt+K".into(),
            ..AppSettings::default()
        };

        let map = ShortcutMap::from_settings(&settings);

        let expected = [
            ShortcutKey::chord(Key::K, CTRL | ALT),
            ShortcutKey::chord(Key::Insert, CTRL),
        ];
        assert_eq!(map.for_id(capture_shortcuts::COPY), expected);
        assert_eq!(map.for_id(pin_shortcuts::COPY), expected);
    }

    #[test]
    fn a_cleared_old_gesture_keeps_the_other_default_keys() {
        let settings = AppSettings {
            copy_hotkey: String::new(),
            ..AppSettings::default()
        };

        let map = ShortcutMap::from_settings(&settings);

        assert_eq!(
            map.for_id(capture_shortcuts::COPY),
            [ShortcutKey::chord(Key::Insert, CTRL)]
        );
    }

    #[test]
    fn an_old_gesture_of_a_bare_letter_stays_unbound_as_it_always_did() {
        let settings = AppSettings {
            undo_hotkey: "Z".into(),
            ..AppSettings::default()
        };

        let map = ShortcutMap::from_settings(&settings);

        assert!(map.for_id(capture_shortcuts::UNDO).is_empty());
    }

    #[test]
    fn the_new_list_wins_over_the_old_gesture() {
        let mut settings = settings_with(capture_shortcuts::UNDO, &["Ctrl+U"]);
        settings.undo_hotkey = "Ctrl+Alt+Z".into();

        let map = ShortcutMap::from_settings(&settings);

        assert_eq!(
            map.for_id(capture_shortcuts::UNDO),
            [ShortcutKey::chord(Key::U, CTRL)]
        );
    }

    // ---- writing the settings ----

    #[test]
    fn save_writes_only_the_actions_that_differ_from_their_defaults() {
        let mut settings = AppSettings::default();
        let map = ShortcutMap::defaults().with_keys(capture_shortcuts::REFRESH, &["F6"]);

        map.save_to(&mut settings);

        assert_eq!(
            settings.key_bindings.keys().collect::<Vec<_>>(),
            [capture_shortcuts::REFRESH]
        );
        assert_eq!(settings.key_bindings[capture_shortcuts::REFRESH], ["F6"]);
    }

    #[test]
    fn save_keeps_the_old_gesture_in_step_with_the_captures_first_chord() {
        let mut settings = AppSettings::default();

        ShortcutMap::defaults()
            .with_keys(capture_shortcuts::UNDO, &["[", "Ctrl+U"])
            .save_to(&mut settings);

        assert_eq!(settings.undo_hotkey, "Ctrl+U"); // the recording editor still reads it
    }

    #[test]
    fn save_clears_the_old_gesture_when_the_action_is_unbound() {
        let mut settings = AppSettings::default();

        ShortcutMap::defaults()
            .with_keys(capture_shortcuts::PIN, &[])
            .save_to(&mut settings);

        assert_eq!(settings.pin_hotkey, "");
        assert!(
            ShortcutMap::from_settings(&settings)
                .for_id(capture_shortcuts::PIN)
                .is_empty()
        );
    }

    #[test]
    fn save_then_read_gives_the_same_keys() {
        let mut settings = AppSettings::default();
        let map = ShortcutMap::defaults()
            .with_keys(capture_shortcuts::COPY, &["Ctrl+K"])
            .with_keys(pin_shortcuts::ZOOM_IN, &["Ctrl+Up", "]"])
            .with_keys(capture_shortcuts::COLOR_FORMAT, &["Alt"]);

        map.save_to(&mut settings);
        let back = ShortcutMap::from_settings(&settings);

        for a in all() {
            assert_eq!(map.for_id(a.id), back.for_id(a.id), "{}", a.id);
        }
    }

    #[test]
    fn save_changing_only_the_captures_copy_leaves_the_pins_copy_alone() {
        // The capture's Copy writes the old CopyHotkey, which a pin falls back on.
        let mut settings = AppSettings::default();

        ShortcutMap::defaults()
            .with_keys(capture_shortcuts::COPY, &["Ctrl+K"])
            .save_to(&mut settings);

        assert_eq!(
            ShortcutMap::from_settings(&settings).for_id(pin_shortcuts::COPY),
            ShortcutMap::defaults().for_id(pin_shortcuts::COPY)
        );
    }

    #[test]
    fn save_keeps_the_lists_of_actions_this_version_does_not_know() {
        // Written by a newer version: an older one must not drop them.
        let mut settings = settings_with("capture.fromTheFuture", &["F9"]);

        ShortcutMap::from_settings(&settings)
            .with_keys(capture_shortcuts::REFRESH, &["F6"])
            .save_to(&mut settings);

        assert_eq!(settings.key_bindings["capture.fromTheFuture"], ["F9"]);
        assert_eq!(settings.key_bindings[capture_shortcuts::REFRESH], ["F6"]);
    }

    #[test]
    fn save_forgets_a_change_taken_back_to_the_default() {
        let mut settings = AppSettings::default();
        ShortcutMap::defaults()
            .with_keys(capture_shortcuts::REFRESH, &["F6"])
            .save_to(&mut settings);

        ShortcutMap::defaults().save_to(&mut settings);

        assert!(settings.key_bindings.is_empty());
    }

    // ---- matching and labels ----

    #[test]
    fn matches_checks_every_key_of_the_action() {
        let map = ShortcutMap::defaults();

        assert!(map.matches(capture_shortcuts::COPY, &KeyInput::press(Key::C, CTRL)));
        assert!(map.matches(capture_shortcuts::COPY, &KeyInput::press(Key::Insert, CTRL)));
        assert!(!map.matches(capture_shortcuts::COPY, &KeyInput::press(Key::V, CTRL)));
    }

    #[test]
    fn label_joins_the_keys_and_is_empty_for_an_unbound_action() {
        let map = ShortcutMap::defaults().with_keys(capture_shortcuts::PRINT, &[]);

        assert_eq!(map.label(capture_shortcuts::COPY), "Ctrl+C / Ctrl+Insert");
        assert_eq!(map.label(capture_shortcuts::PRINT), "");
    }
}
