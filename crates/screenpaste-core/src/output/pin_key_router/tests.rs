//! A focused pin's key table (Snipaste's pin keys by default, every one rebindable): 1-6
//! turn, flip and recolour it, + and - zoom (with Ctrl: opacity), the arrows move it, W/A/S/D
//! move the cursor, and the outputs follow the settings. + and - go by the character the key
//! types on the current layout, since where they sit differs between layouts. Esc and Ctrl+W
//! close the pin so it can be brought back; Shift+Esc destroys it (C# `PinKeyRouterTests.cs`).

use super::*;
use crate::input::key_chord::KeyChord;
use crate::input::shortcut_key::ShortcutKeyKind;
use crate::settings::app_settings::AppSettings;
use crate::settings::shortcut_actions::{ShortcutArea, all};

const NONE: ModifierKeys = ModifierKeys::NONE;
const CTRL: ModifierKeys = ModifierKeys::CONTROL;
const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
const ALT: ModifierKeys = ModifierKeys::ALT;

use PinCommand as P;

fn router() -> PinKeyRouter<'static> {
    PinKeyRouter::new(ShortcutMap::defaults())
}

fn route(ctx: PinKeyContext) -> PinCommand {
    router().route(&ctx)
}

fn press(key: Key, modifiers: ModifierKeys) -> PinKeyContext {
    PinKeyContext {
        key,
        modifiers,
        ..PinKeyContext::default()
    }
}

fn press_typing(key: Key, modifiers: ModifierKeys, text: &str) -> PinKeyContext {
    PinKeyContext {
        text: Some(text.to_owned()),
        ..press(key, modifiers)
    }
}

fn from_settings(settings: AppSettings) -> ShortcutMap {
    ShortcutMap::from_settings(&settings)
}

// ---------------------------------------------------------------- digits ---

#[test]
fn digit_turns_flips_or_recolours_the_pin() {
    let rows = [
        (Key::D1, P::RotateClockwise),
        (Key::D2, P::RotateCounterClockwise),
        (Key::D3, P::FlipHorizontal),
        (Key::D4, P::FlipVertical),
        (Key::D5, P::ToggleGrayscale),
        (Key::D6, P::ToggleInvert),
        (Key::NumPad1, P::RotateClockwise),
        (Key::NumPad6, P::ToggleInvert),
    ];
    for (key, expected) in rows {
        assert_eq!(route(press(key, NONE)), expected, "{key:?}");
    }
}

#[test]
fn digit_with_a_modifier_does_nothing() {
    assert_eq!(route(press(Key::D1, CTRL)), P::None);
    assert_eq!(route(press(Key::D3, SHIFT)), P::None);
}

#[test]
fn digit_is_matched_by_key_even_where_it_types_another_character() {
    // AZERTY: the 6 key types "-" unshifted; it still inverts.
    assert_eq!(route(press_typing(Key::D6, NONE, "-")), P::ToggleInvert);
}

#[test]
fn other_keys_do_nothing() {
    for key in [Key::D7, Key::D0, Key::Q, Key::F4] {
        assert_eq!(route(press(key, NONE)), P::None, "{key:?}");
    }
}

// ---------------------------------------------------------------- zoom & opacity ---

#[test]
fn plus_and_minus_by_their_character_zoom_or_with_ctrl_change_the_opacity() {
    let rows = [
        (Key::OemPlus, NONE, "=", P::ZoomIn),
        (Key::OemPlus, SHIFT, "=", P::ZoomIn),
        (Key::OemPlus, NONE, "+", P::ZoomIn),
        (Key::OemMinus, NONE, "-", P::ZoomOut),
        (Key::OemPlus, CTRL, "=", P::OpacityUp),
        (Key::OemPlus, CTRL | SHIFT, "+", P::OpacityUp),
        (Key::OemMinus, CTRL, "-", P::OpacityDown),
    ];
    for (key, modifiers, text, expected) in rows {
        assert_eq!(
            route(press_typing(key, modifiers, text)),
            expected,
            "{key:?} {modifiers:?} {text}"
        );
    }
}

#[test]
fn plus_and_minus_wherever_the_layout_puts_them_go_by_the_character() {
    // A layout may put + and - on any OEM key: the character decides, not the key.
    assert_eq!(route(press_typing(Key::Oem6, NONE, "+")), P::ZoomIn);
    assert_eq!(route(press_typing(Key::OemQuestion, NONE, "-")), P::ZoomOut);
}

#[test]
fn numpad_plus_and_minus_work_without_a_character() {
    let rows = [
        (Key::Add, NONE, P::ZoomIn),
        (Key::Subtract, NONE, P::ZoomOut),
        (Key::Add, CTRL, P::OpacityUp),
        (Key::Subtract, CTRL, P::OpacityDown),
    ];
    for (key, modifiers, expected) in rows {
        assert_eq!(
            route(press(key, modifiers)),
            expected,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn plus_with_alt_does_nothing() {
    assert_eq!(route(press_typing(Key::OemPlus, ALT, "=")), P::None);
}

#[test]
fn a_gesture_bound_to_ctrl_plus_wins_over_the_opacity() {
    let keys = ShortcutMap::defaults().with_keys(ps::COPY, &["Ctrl+OemPlus"]);

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press_typing(Key::OemPlus, CTRL, "=")),
        P::Copy
    );
}

// ---------------------------------------------------------------- outputs ---

#[test]
fn default_gestures_copy_save_quick_save_and_print() {
    let rows = [
        (Key::C, CTRL, P::Copy),
        (Key::S, CTRL, P::Save),
        (Key::S, CTRL | SHIFT, P::QuickSave),
        (Key::P, CTRL, P::Print),
    ];
    for (key, modifiers, expected) in rows {
        assert_eq!(
            route(press(key, modifiers)),
            expected,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn copy_gesture_follows_the_settings() {
    // Arrange
    let keys = from_settings(AppSettings {
        copy_hotkey: "Ctrl+Shift+K".into(),
        ..AppSettings::default()
    });
    let router = PinKeyRouter::new(&keys);

    // Act / Assert
    assert_eq!(router.route(&press(Key::K, CTRL | SHIFT)), P::Copy);
    assert_eq!(router.route(&press(Key::C, CTRL)), P::None);
}

#[test]
fn unbound_copy_gesture_leaves_ctrl_insert_copying() {
    let keys = from_settings(AppSettings {
        copy_hotkey: String::new(),
        ..AppSettings::default()
    });
    let router = PinKeyRouter::new(&keys);

    assert_eq!(router.route(&press(Key::C, CTRL)), P::None);
    assert_eq!(router.route(&press(Key::Insert, CTRL)), P::Copy);
}

#[test]
fn quick_save_wins_when_both_save_gestures_are_the_same() {
    let keys = from_settings(AppSettings {
        quick_save_hotkey: "Ctrl+S".into(),
        ..AppSettings::default()
    });

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press(Key::S, CTRL)),
        P::QuickSave
    );
}

#[test]
fn bare_letter_in_the_settings_stays_unbound() {
    let keys = from_settings(AppSettings {
        save_hotkey: "S".into(),
        ..AppSettings::default()
    });

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press(Key::S, NONE)),
        P::NudgeCursor
    );
}

#[test]
fn fixed_chords() {
    let rows = [
        (Key::Insert, CTRL, P::Copy),
        (Key::C, CTRL | ALT, P::CopyAsFile),
        (Key::P, CTRL | SHIFT, P::OpenSettings),
        (Key::Apps, NONE, P::OpenMenu),
    ];
    for (key, modifiers, expected) in rows {
        assert_eq!(
            route(press(key, modifiers)),
            expected,
            "{key:?} {modifiers:?}"
        );
    }
}

// ---------------------------------------------------------------- moving ---

#[test]
fn arrows_move_the_pin() {
    for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
        assert_eq!(route(press(key, NONE)), P::Move, "{key:?}");
    }
}

#[test]
fn wasd_moves_the_cursor() {
    for key in [Key::W, Key::A, Key::S, Key::D] {
        assert_eq!(route(press(key, NONE)), P::NudgeCursor, "{key:?}");
    }
}

#[test]
fn arrows_and_wasd_with_a_modifier_do_nothing() {
    assert_eq!(route(press(Key::Left, SHIFT)), P::None);
    assert_eq!(route(press(Key::W, ALT)), P::None);
}

// ---------------------------------------------------------------- close ---

#[test]
fn esc_closes_the_pin() {
    assert_eq!(route(press(Key::Escape, NONE)), P::Close);
}

#[test]
fn shift_esc_destroys_the_pin() {
    assert_eq!(route(press(Key::Escape, SHIFT)), P::Destroy);
}

#[test]
fn esc_with_another_modifier_still_only_closes() {
    for modifiers in [CTRL, ALT, CTRL | SHIFT] {
        assert_eq!(
            route(press(Key::Escape, modifiers)),
            P::Close,
            "{modifiers:?}"
        );
    }
}

#[test]
fn ctrl_w_closes_the_pin() {
    assert_eq!(route(press(Key::W, CTRL)), P::Close);
}

#[test]
fn ctrl_shift_w_does_nothing() {
    assert_eq!(route(press(Key::W, CTRL | SHIFT)), P::None);
}

#[test]
fn a_gesture_bound_to_ctrl_w_wins_over_closing() {
    let keys = from_settings(AppSettings {
        copy_hotkey: "Ctrl+W".into(),
        ..AppSettings::default()
    });

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press(Key::W, CTRL)),
        P::Copy
    );
}

#[test]
fn a_gesture_bound_to_esc_does_not_take_over_closing() {
    let keys = from_settings(AppSettings {
        copy_hotkey: "Shift+Esc".into(),
        ..AppSettings::default()
    });

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press(Key::Escape, SHIFT)),
        P::Destroy
    );
}

// ---------------------------------------------------------------- auto-repeat ---

#[test]
fn held_keys_keep_zooming_fading_and_moving() {
    let commands = [
        P::ZoomIn,
        P::ZoomOut,
        P::OpacityUp,
        P::OpacityDown,
        P::Move,
        P::NudgeCursor,
    ];
    for command in commands {
        assert!(command.runs_on_repeat(), "{command:?}");
    }
}

#[test]
fn held_keys_run_one_shot_commands_once() {
    let commands = [
        P::RotateClockwise,
        P::FlipHorizontal,
        P::ToggleGrayscale,
        P::ToggleInvert,
        P::Copy,
        P::Save,
        P::Print,
        P::OpenSettings,
        P::OpenMenu,
        P::Close,
        P::Destroy,
    ];
    for command in commands {
        assert!(!command.runs_on_repeat(), "{command:?}");
    }
}

// ---------------------------------------------------------------- clipboard ---

#[test]
fn ctrl_v_replaces_the_pin_with_the_clipboard() {
    assert_eq!(route(press(Key::V, CTRL)), P::PasteClipboard);
}

#[test]
fn ctrl_shift_c_copies_the_text_the_pin_was_made_from() {
    assert_eq!(route(press(Key::C, CTRL | SHIFT)), P::CopyText);
}

#[test]
fn ctrl_c_still_follows_the_copy_gesture() {
    assert_eq!(route(press(Key::C, CTRL)), P::Copy);
}

#[test]
fn clipboard_commands_run_once_per_press() {
    for command in [P::PasteClipboard, P::CopyText] {
        assert!(!command.runs_on_repeat(), "{command:?}");
    }
}

// ---------------------------------------------------------------- multi-selection ---

#[test]
fn ctrl_a_selects_every_shown_pin() {
    assert_eq!(route(press(Key::A, CTRL)), P::SelectAll);
}

#[test]
fn a_gesture_bound_to_ctrl_a_wins_over_selecting_all() {
    let keys = from_settings(AppSettings {
        copy_hotkey: "Ctrl+A".into(),
        ..AppSettings::default()
    });

    assert_eq!(
        PinKeyRouter::new(&keys).route(&press(Key::A, CTRL)),
        P::Copy
    );
}

#[test]
fn bare_a_still_moves_the_cursor() {
    assert_eq!(route(press(Key::A, NONE)), P::NudgeCursor);
}

// ---------------------------------------------------------------- loupe ---

fn with_loupe(key: Key, modifiers: ModifierKeys) -> PinKeyContext {
    PinKeyContext {
        loupe_visible: true,
        ..press(key, modifiers)
    }
}

#[test]
fn c_with_the_loupe_showing_copies_the_colour() {
    assert_eq!(route(with_loupe(Key::C, NONE)), P::CopyLoupeColor);
}

#[test]
fn c_without_the_loupe_does_nothing() {
    assert_eq!(route(press(Key::C, NONE)), P::None);
}

#[test]
fn ctrl_c_with_the_loupe_showing_still_copies_the_pin() {
    assert_eq!(route(with_loupe(Key::C, CTRL)), P::Copy);
}

#[test]
fn alt_tap_turns_the_loupe_on_and_off() {
    for loupe_visible in [false, true] {
        let ctx = PinKeyContext {
            loupe_visible,
            ..press(Key::LeftAlt, NONE)
        };

        assert_eq!(
            router().route_tap(ALT, &ctx),
            P::ToggleLoupe,
            "{loupe_visible}"
        );
    }
}

#[test]
fn shift_tap_with_the_loupe_showing_cycles_the_colour_format() {
    assert_eq!(
        router().route_tap(SHIFT, &with_loupe(Key::LeftShift, NONE)),
        P::CycleLoupeFormat
    );
}

#[test]
fn shift_tap_without_the_loupe_does_nothing() {
    assert_eq!(
        router().route_tap(SHIFT, &press(Key::LeftShift, NONE)),
        P::None
    );
}

#[test]
fn other_taps_do_nothing() {
    for tapped in [CTRL, ModifierKeys::WINDOWS] {
        assert_eq!(
            router().route_tap(tapped, &with_loupe(Key::LeftCtrl, NONE)),
            P::None,
            "{tapped:?}"
        );
    }
}

#[test]
fn selection_and_loupe_commands_run_once_per_press() {
    let commands = [
        P::SelectAll,
        P::CopyLoupeColor,
        P::ToggleLoupe,
        P::CycleLoupeFormat,
    ];
    for command in commands {
        assert!(!command.runs_on_repeat(), "{command:?}");
    }
}

// ---------------------------------------------------------------- rebinding ---

fn run(key: ShortcutKey) -> PinRoute {
    let ctx = PinKeyContext {
        loupe_visible: true,
        ..PinKeyContext::default()
    };
    let router = router();
    match key.kind() {
        ShortcutKeyKind::Chord => router.resolve(&PinKeyContext {
            key: key.key(),
            modifiers: key.modifiers(),
            ..ctx
        }),
        ShortcutKeyKind::Character if key.modifiers() == NONE => {
            router.resolve_text(&key.character().to_string(), &ctx)
        }
        ShortcutKeyKind::Character => router.resolve(&PinKeyContext {
            key: Key::OemPlus,
            modifiers: key.modifiers(),
            text: Some(key.character().to_string()),
            ..ctx
        }),
        ShortcutKeyKind::Tap => router.resolve_tap(key.modifiers(), &ctx),
    }
}

#[test]
fn every_default_key_reaches_its_own_action() {
    for action in all().iter().filter(|a| a.area == ShortcutArea::Pin) {
        for &key in action.default_keys() {
            assert_eq!(
                run(key).action.map(|a| a.id),
                Some(action.id),
                "{key} should run {}",
                action.id
            );
        }
    }
}

#[test]
fn a_rebound_key_runs_the_action_and_the_old_key_no_longer() {
    let keys = ShortcutMap::defaults().with_keys(ps::ROTATE_CLOCKWISE, &["R"]);
    let router = PinKeyRouter::new(&keys);

    assert_eq!(router.route(&press(Key::R, NONE)), P::RotateClockwise);
    assert_eq!(router.route(&press(Key::D1, NONE)), P::None);
}

#[test]
fn a_rebound_move_key_still_tells_its_direction() {
    let keys = ShortcutMap::defaults().with_keys(ps::MOVE_UP, &["I"]);

    let route = PinKeyRouter::new(&keys).resolve(&press(Key::I, NONE));

    assert_eq!(route.command, P::Move);
    assert_eq!(
        route.action.and_then(|a| a.canonical),
        Some(KeyChord::new(Key::Up, NONE))
    );
}

#[test]
fn a_typed_character_reaches_an_action_bound_to_it() {
    assert_eq!(router().route_text("+", &press(Key::None, NONE)), P::ZoomIn);
    let keys = ShortcutMap::defaults().with_keys(ps::INVERT, &["!"]);
    assert_eq!(
        PinKeyRouter::new(&keys).route_text("!", &press(Key::None, NONE)),
        P::ToggleInvert
    );
}

#[test]
fn esc_closes_with_any_modifier_only_while_esc_is_a_close_key() {
    let keys = ShortcutMap::defaults().with_keys(ps::CLOSE, &["Ctrl+W"]);
    let router = PinKeyRouter::new(&keys);

    assert_eq!(router.route(&press(Key::Escape, NONE)), P::None);
    assert_eq!(router.route(&press(Key::Escape, CTRL)), P::None);
    assert_eq!(router.route(&press(Key::Escape, SHIFT)), P::Destroy);
}
