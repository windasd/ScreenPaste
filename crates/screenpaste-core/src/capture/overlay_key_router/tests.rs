//! The capture overlay's key table: which command a key press runs in each phase and state.
//! The window only builds the context and executes the result, so the precedence rules (text
//! box first, the Esc chain, QuickSave before Save ...) live and are tested here
//! (C# `OverlayKeyRouterTests.cs`).

use super::*;
use crate::input::key_chord::KeyChord;
use crate::settings::app_settings::AppSettings;
use crate::settings::shortcut_actions::{ShortcutArea, ShortcutContexts, all};

const NONE: ModifierKeys = ModifierKeys::NONE;
const CTRL: ModifierKeys = ModifierKeys::CONTROL;
const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
const ALT: ModifierKeys = ModifierKeys::ALT;

use OverlayCommand as C;

fn router() -> OverlayKeyRouter<'static> {
    OverlayKeyRouter::new(ShortcutMap::defaults())
}

fn route(ctx: OverlayKeyContext) -> OverlayCommand {
    router().route(&ctx)
}

fn route_tap(tapped: ModifierKeys, ctx: OverlayKeyContext) -> OverlayCommand {
    router().route_tap(tapped, &ctx)
}

fn route_text(text: &str, ctx: OverlayKeyContext) -> OverlayCommand {
    router().route_text(text, &ctx)
}

/// The defaults with `id` bound to `keys`.
fn rebound(id: &str, keys: &[&str]) -> ShortcutMap {
    ShortcutMap::defaults().with_keys(id, keys)
}

fn selecting(key: Key, modifiers: ModifierKeys) -> OverlayKeyContext {
    OverlayKeyContext {
        phase: OverlayPhase::Selecting,
        key,
        modifiers,
        loupe_visible: true,
        ..OverlayKeyContext::default()
    }
}

fn editing(key: Key, modifiers: ModifierKeys) -> OverlayKeyContext {
    OverlayKeyContext {
        phase: OverlayPhase::Editing,
        ..selecting(key, modifiers)
    }
}

fn typing(key: Key, modifiers: ModifierKeys) -> OverlayKeyContext {
    OverlayKeyContext {
        text_box_active: true,
        ..editing(key, modifiers)
    }
}

fn dragging(ctx: OverlayKeyContext) -> OverlayKeyContext {
    OverlayKeyContext {
        dragging: true,
        ..ctx
    }
}

fn selected(ctx: OverlayKeyContext) -> OverlayKeyContext {
    OverlayKeyContext {
        has_selection: true,
        ..ctx
    }
}

fn declined(ctx: OverlayKeyContext) -> OverlayKeyContext {
    OverlayKeyContext {
        text_box_declined: true,
        ..ctx
    }
}

fn drop_down(ctx: OverlayKeyContext) -> OverlayKeyContext {
    OverlayKeyContext {
        drop_down_open: true,
        ..ctx
    }
}

fn with_tool(ctx: OverlayKeyContext, tool: ToolKind) -> OverlayKeyContext {
    OverlayKeyContext { tool, ..ctx }
}

fn in_phase(phase: OverlayPhase, key: Key, modifiers: ModifierKeys) -> OverlayKeyContext {
    OverlayKeyContext {
        phase,
        ..selecting(key, modifiers)
    }
}

const BOTH_PHASES: [OverlayPhase; 2] = [OverlayPhase::Selecting, OverlayPhase::Editing];

// ---------------------------------------------------------------- Esc chain ---

#[test]
fn esc_while_selecting_closes_the_overlay() {
    assert_eq!(route(selecting(Key::Escape, NONE)), C::Close);
}

#[test]
fn esc_while_editing_cancels_a_framed_source_drag_first() {
    let ctx = OverlayKeyContext {
        framed_source_dragging: true,
        has_selection: true,
        ..editing(Key::Escape, NONE)
    };

    assert_eq!(route(ctx), C::CancelFramedDrag);
}

#[test]
fn esc_while_editing_then_deselects_the_annotation() {
    assert_eq!(route(selected(editing(Key::Escape, NONE))), C::Deselect);
}

#[test]
fn esc_while_editing_with_nothing_selected_asks_before_closing() {
    assert_eq!(route(editing(Key::Escape, NONE)), C::ConfirmClose);
}

// ---------------------------------------------------------------- text box ---

#[test]
fn esc_or_enter_while_typing_commits_the_text() {
    for (key, modifiers) in [(Key::Escape, NONE), (Key::Enter, NONE), (Key::Enter, CTRL)] {
        assert_eq!(
            route(typing(key, modifiers)),
            C::CommitText,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn other_keys_while_typing_pass_through_to_the_text_box() {
    let rows = [
        (Key::Enter, SHIFT), // a new line in the box
        (Key::C, NONE),      // typing, not the loupe's copy
        (Key::Z, CTRL),      // the box's own undo goes first
        (Key::S, CTRL),
        (Key::Delete, NONE),
        (Key::Left, NONE),
    ];
    for (key, modifiers) in rows {
        let ctx = selected(typing(key, modifiers));

        assert_eq!(route(ctx), C::PassThrough, "{key:?} {modifiers:?}");
    }
}

#[test]
fn ime_processed_keys_while_typing_belong_to_the_ime() {
    // Enter confirms and Esc cancels a CJK composition; neither may end the text edit.
    for key in [Key::Enter, Key::Escape] {
        let ctx = OverlayKeyContext {
            ime_processed: true,
            ..typing(key, NONE)
        };

        assert_eq!(route(ctx), C::PassThrough, "{key:?}");
    }
}

#[test]
fn gestures_the_text_box_left_unhandled_still_run() {
    let rows = [
        (Key::S, CTRL, C::Save),
        (Key::S, CTRL | SHIFT, C::QuickSave),
        (Key::Z, CTRL, C::Undo),
        (Key::C, CTRL, C::Copy),
        (Key::T, CTRL, C::Pin),
        (Key::P, CTRL, C::Print),
    ];
    for (key, modifiers, expected) in rows {
        let ctx = declined(typing(key, modifiers));

        assert_eq!(route(ctx), expected, "{key:?} {modifiers:?}");
    }
}

#[test]
fn unmodified_keys_the_text_box_left_unhandled_are_still_typing() {
    for key in [Key::C, Key::Delete] {
        let ctx = selected(declined(typing(key, NONE)));

        assert_eq!(route(ctx), C::PassThrough, "{key:?}");
    }
}

#[test]
fn a_bare_letter_gesture_never_fires_while_typing() {
    let bindings = rebound(cs::COPY, &["C"]);
    let ctx = declined(typing(Key::C, NONE));

    assert_eq!(OverlayKeyRouter::new(&bindings).route(&ctx), C::PassThrough);
}

#[test]
fn keys_while_the_font_list_is_open_belong_to_the_list() {
    assert_eq!(route(drop_down(editing(Key::Escape, NONE))), C::PassThrough);
}

// ---------------------------------------------------------------- loupe ---

#[test]
fn c_with_the_loupe_visible_copies_its_colour_in_both_phases() {
    assert_eq!(route(selecting(Key::C, NONE)), C::CopyLoupeColor);
    assert_eq!(route(editing(Key::C, NONE)), C::CopyLoupeColor);
}

#[test]
fn c_with_the_loupe_hidden_does_nothing() {
    let ctx = OverlayKeyContext {
        loupe_visible: false,
        ..selecting(Key::C, NONE)
    };

    assert_eq!(route(ctx), C::None);
}

#[test]
fn c_with_a_modifier_is_not_the_loupe_copy() {
    for modifiers in [SHIFT, ALT] {
        assert_eq!(
            route(selecting(Key::C, modifiers)),
            C::None,
            "{modifiers:?}"
        );
    }
}

#[test]
fn ctrl_c_while_editing_copies_the_capture_not_the_loupe_colour() {
    assert_eq!(route(editing(Key::C, CTRL)), C::Copy);
}

#[test]
fn a_shift_tap_with_the_loupe_visible_cycles_the_colour_format() {
    assert_eq!(
        route_tap(SHIFT, selecting(Key::LeftShift, NONE)),
        C::CycleLoupeFormat
    );
    assert_eq!(
        route_tap(SHIFT, editing(Key::RightShift, NONE)),
        C::CycleLoupeFormat
    );
}

#[test]
fn a_shift_tap_with_the_loupe_hidden_or_while_typing_does_nothing() {
    let hidden = OverlayKeyContext {
        loupe_visible: false,
        ..selecting(Key::LeftShift, NONE)
    };

    assert_eq!(route_tap(SHIFT, hidden), C::None);
    assert_eq!(route_tap(SHIFT, typing(Key::LeftShift, NONE)), C::None);
}

#[test]
fn an_alt_tap_is_not_the_colour_format_toggle() {
    assert_ne!(
        route_tap(ALT, selecting(Key::LeftAlt, NONE)),
        C::CycleLoupeFormat
    );
    assert_eq!(route_tap(ALT, editing(Key::LeftAlt, NONE)), C::None);
}

// ---------------------------------------------------------------- editing keys ---

#[test]
fn delete_with_an_annotation_selected_deletes_it() {
    assert_eq!(
        route(selected(editing(Key::Delete, NONE))),
        C::DeleteSelected
    );
}

#[test]
fn delete_with_nothing_selected_does_nothing() {
    assert_eq!(route(editing(Key::Delete, NONE)), C::None);
}

#[test]
fn default_gestures_while_editing_run_their_command() {
    let rows = [
        (Key::Z, CTRL, C::Undo),
        (Key::Y, CTRL, C::Redo),
        (Key::C, CTRL, C::Copy),
        (Key::S, CTRL, C::Save),
        (Key::S, CTRL | SHIFT, C::QuickSave),
        (Key::T, CTRL, C::Pin),
        (Key::P, CTRL, C::Print),
    ];
    for (key, modifiers, expected) in rows {
        assert_eq!(
            route(editing(key, modifiers)),
            expected,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn ctrl_shift_z_clears_everything_never_undoes() {
    assert_eq!(route(editing(Key::Z, CTRL | SHIFT)), C::ClearAll);
}

#[test]
fn quick_save_takes_precedence_over_save_when_both_share_a_chord() {
    let bindings = rebound(cs::SAVE, &["Ctrl+S"]).with_keys(cs::QUICK_SAVE, &["Ctrl+S"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::S, CTRL)),
        C::QuickSave
    );
}

#[test]
fn editing_keys_while_selecting_do_nothing() {
    let rows = [
        (Key::Z, CTRL),
        (Key::C, CTRL),
        (Key::S, CTRL),
        (Key::Delete, NONE),
    ];
    for (key, modifiers) in rows {
        let ctx = selected(selecting(key, modifiers));

        assert_eq!(route(ctx), C::None, "{key:?} {modifiers:?}");
    }
}

// ---------------------------------------------------------------- selecting phase ---

#[test]
fn tab_while_selecting_toggles_the_detection_mode() {
    assert_eq!(route(selecting(Key::Tab, NONE)), C::ToggleDetectMode);
}

#[test]
fn tab_mid_drag_does_nothing() {
    assert_eq!(route(dragging(selecting(Key::Tab, NONE))), C::None);
}

#[test]
fn tab_while_editing_is_not_the_detection_toggle() {
    assert_ne!(route(editing(Key::Tab, NONE)), C::ToggleDetectMode);
}

#[test]
fn ctrl_a_cycles_the_screen_area_in_both_phases() {
    assert_eq!(route(selecting(Key::A, CTRL)), C::CycleScreenArea);
    assert_eq!(route(editing(Key::A, CTRL)), C::CycleScreenArea);
}

#[test]
fn ctrl_a_mid_drag_does_nothing() {
    assert_eq!(route(dragging(selecting(Key::A, CTRL))), C::None);
    assert_eq!(route(dragging(editing(Key::A, CTRL))), C::None);
}

#[test]
fn ctrl_a_while_typing_selects_the_text() {
    assert_eq!(route(typing(Key::A, CTRL)), C::PassThrough);
}

#[test]
fn a_gesture_bound_to_ctrl_a_wins_over_the_screen_cycle_while_editing() {
    let bindings = rebound(cs::COPY, &["Ctrl+A"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::A, CTRL)),
        C::Copy
    );
}

#[test]
fn wasd_nudges_the_cursor_in_both_phases() {
    for key in [Key::W, Key::A, Key::S, Key::D] {
        assert_eq!(route(selecting(key, NONE)), C::NudgeCursor, "{key:?}");
        assert_eq!(route(editing(key, NONE)), C::NudgeCursor, "{key:?}");
    }
}

#[test]
fn wasd_with_the_left_button_held_nudges_the_drag() {
    // Snipaste's LMB+WASD: the drag follows the cursor, a pixel at a time.
    for key in [Key::W, Key::D] {
        assert_eq!(
            route(dragging(selecting(key, NONE))),
            C::NudgeCursor,
            "{key:?}"
        );
        assert_eq!(
            route(dragging(editing(key, NONE))),
            C::NudgeCursor,
            "{key:?}"
        );
    }
}

#[test]
fn shift_wasd_nudges_only_mid_drag() {
    // A Shift+drag square can be fine-tuned; on its own Shift+W is not a nudge.
    assert_eq!(route(dragging(selecting(Key::W, SHIFT))), C::NudgeCursor);
    assert_eq!(route(selecting(Key::W, SHIFT)), C::None);
}

#[test]
fn chorded_wasd_is_not_a_nudge() {
    for (key, modifiers) in [(Key::W, CTRL), (Key::D, ALT)] {
        assert_eq!(route(selecting(key, modifiers)), C::None, "{key:?}");
        assert_ne!(route(editing(key, modifiers)), C::NudgeCursor, "{key:?}");
    }
}

#[test]
fn ctrl_s_while_editing_still_saves_not_nudges() {
    assert_eq!(route(editing(Key::S, CTRL)), C::Save);
}

#[test]
fn wasd_while_typing_is_typing() {
    for key in [Key::W, Key::S] {
        assert_eq!(route(typing(key, NONE)), C::PassThrough, "{key:?}");
        assert_eq!(
            route(declined(typing(key, NONE))),
            C::PassThrough,
            "{key:?}"
        );
    }
}

#[test]
fn arrows_while_selecting_nudge_the_cursor() {
    for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
        assert_eq!(route(selecting(key, NONE)), C::NudgeCursor, "{key:?}");
        assert_eq!(
            route(dragging(selecting(key, NONE))),
            C::NudgeCursor,
            "{key:?}"
        );
    }
}

#[test]
fn arrows_while_editing_are_not_the_cursor_nudge() {
    // Once a region is chosen the arrows move it (or the selected annotation) instead.
    for key in [Key::Up, Key::Left] {
        assert_ne!(route(editing(key, NONE)), C::NudgeCursor, "{key:?}");
    }
}

// ---------------------------------------------------------------- region keys ---

#[test]
fn arrows_while_editing_move_the_region() {
    for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
        let repeat = OverlayKeyContext {
            is_repeat: true,
            ..editing(key, NONE)
        };

        assert_eq!(route(editing(key, NONE)), C::MoveRegion, "{key:?}");
        assert_eq!(route(repeat), C::MoveRegion, "{key:?}");
    }
}

#[test]
fn arrows_with_an_annotation_selected_leave_the_region_alone() {
    // The selected annotation owns the plain arrows.
    assert_ne!(route(selected(editing(Key::Left, NONE))), C::MoveRegion);
}

#[test]
fn ctrl_arrows_while_editing_grow_the_region() {
    for key in [Key::Up, Key::Right] {
        assert_eq!(route(editing(key, CTRL)), C::GrowRegion, "{key:?}");
        assert_eq!(
            route(selected(editing(key, CTRL))),
            C::GrowRegion,
            "{key:?}"
        );
    }
}

#[test]
fn shift_arrows_while_editing_shrink_the_region() {
    for key in [Key::Down, Key::Left] {
        assert_eq!(route(editing(key, SHIFT)), C::ShrinkRegion, "{key:?}");
        assert_eq!(
            route(selected(editing(key, SHIFT))),
            C::ShrinkRegion,
            "{key:?}"
        );
    }
}

#[test]
fn region_arrows_mid_drag_do_nothing() {
    // A handle resize or a drawing owns the region until the button is up.
    for modifiers in [NONE, CTRL, SHIFT] {
        assert_eq!(
            route(dragging(editing(Key::Up, modifiers))),
            C::None,
            "{modifiers:?}"
        );
    }
}

#[test]
fn other_chorded_arrows_while_editing_do_nothing() {
    for modifiers in [CTRL | SHIFT, ALT] {
        assert_eq!(
            route(editing(Key::Right, modifiers)),
            C::None,
            "{modifiers:?}"
        );
    }
}

#[test]
fn chorded_arrows_while_selecting_do_not_resize_anything() {
    for (key, modifiers) in [(Key::Up, CTRL), (Key::Down, SHIFT)] {
        assert_eq!(route(selecting(key, modifiers)), C::None, "{key:?}");
    }
}

#[test]
fn arrows_while_typing_move_the_caret() {
    for (key, modifiers) in [(Key::Up, NONE), (Key::Left, CTRL), (Key::Right, SHIFT)] {
        assert_eq!(route(typing(key, modifiers)), C::PassThrough, "{key:?}");
    }
}

#[test]
fn a_gesture_bound_to_ctrl_arrow_wins_over_the_region_grow() {
    let bindings = rebound(cs::SAVE, &["Ctrl+Right"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::Right, CTRL)),
        C::Save
    );
}

#[test]
fn space_while_selecting_accepts_the_detected_area() {
    let ctx = OverlayKeyContext {
        has_detected_area: true,
        ..selecting(Key::Space, NONE)
    };

    assert_eq!(route(ctx), C::AcceptDetected);
}

#[test]
fn space_while_selecting_with_nothing_detected_does_nothing() {
    assert_eq!(route(selecting(Key::Space, NONE)), C::None);
}

#[test]
fn space_mid_drag_holds_the_area_to_move_it_in_both_phases() {
    let selecting_drag = OverlayKeyContext {
        has_detected_area: true,
        ..dragging(selecting(Key::Space, NONE))
    };
    let square_drag = dragging(selecting(Key::Space, SHIFT));
    let resizing = dragging(editing(Key::Space, NONE));

    assert_eq!(route(selecting_drag), C::HoldToMove);
    assert_eq!(route(square_drag), C::HoldToMove);
    assert_eq!(route(resizing), C::HoldToMove);
}

#[test]
fn space_while_typing_is_a_space() {
    assert_eq!(route(dragging(typing(Key::Space, NONE))), C::PassThrough);
}

#[test]
fn an_alt_tap_while_selecting_toggles_the_guide_lines() {
    let hidden_loupe = OverlayKeyContext {
        loupe_visible: false,
        ..selecting(Key::RightAlt, NONE)
    };

    assert_eq!(
        route_tap(ALT, selecting(Key::LeftAlt, NONE)),
        C::ToggleGuideLines
    );
    assert_eq!(route_tap(ALT, hidden_loupe), C::ToggleGuideLines);
}

#[test]
fn a_ctrl_tap_does_nothing() {
    assert_eq!(route_tap(CTRL, selecting(Key::LeftCtrl, NONE)), C::None);
}

// ---------------------------------------------------------------- outputs ---

#[test]
fn enter_while_editing_runs_the_enter_action() {
    assert_eq!(route(editing(Key::Enter, NONE)), C::RunEnterAction);
    assert_eq!(
        route(selected(editing(Key::Enter, NONE))),
        C::RunEnterAction
    );
}

#[test]
fn enter_while_typing_commits_the_text_never_the_enter_action() {
    let ime = OverlayKeyContext {
        ime_processed: true,
        ..typing(Key::Enter, NONE)
    };

    assert_eq!(route(typing(Key::Enter, NONE)), C::CommitText);
    assert_eq!(route(declined(typing(Key::Enter, NONE))), C::PassThrough);
    assert_eq!(route(ime), C::PassThrough);
}

#[test]
fn chorded_enter_while_editing_is_not_the_enter_action() {
    for modifiers in [SHIFT, CTRL, ALT] {
        assert_eq!(
            route(editing(Key::Enter, modifiers)),
            C::None,
            "{modifiers:?}"
        );
    }
}

#[test]
fn enter_mid_drag_or_while_selecting_does_nothing() {
    assert_eq!(route(dragging(editing(Key::Enter, NONE))), C::None);
    assert_eq!(route(selecting(Key::Enter, NONE)), C::None);
}

#[test]
fn enter_with_the_font_list_open_picks_the_font() {
    assert_eq!(route(drop_down(editing(Key::Enter, NONE))), C::PassThrough);
}

#[test]
fn ctrl_insert_while_editing_copies() {
    assert_eq!(route(editing(Key::Insert, CTRL)), C::Copy);
}

#[test]
fn ctrl_insert_still_copies_when_the_copy_gesture_is_rebound() {
    // Copy's second key stays when an old settings file cleared the Copy gesture.
    let keys = ShortcutMap::from_settings(&AppSettings {
        copy_hotkey: String::new(),
        ..AppSettings::default()
    });

    assert_eq!(
        OverlayKeyRouter::new(&keys).route(&editing(Key::Insert, CTRL)),
        C::Copy
    );
}

#[test]
fn insert_without_ctrl_or_while_selecting_does_nothing() {
    assert_eq!(route(editing(Key::Insert, NONE)), C::None);
    assert_eq!(route(editing(Key::Insert, SHIFT)), C::None);
    assert_eq!(route(selecting(Key::Insert, CTRL)), C::None);
}

#[test]
fn ctrl_alt_c_while_editing_copies_as_a_file() {
    assert_eq!(route(editing(Key::C, CTRL | ALT)), C::CopyAsFile);
}

#[test]
fn ctrl_alt_c_while_selecting_or_typing_does_not_copy_a_file() {
    assert_eq!(route(selecting(Key::C, CTRL | ALT)), C::None);
    // AltGr is Ctrl+Alt: on some layouts it types a letter, so it stays the box's.
    assert_eq!(route(declined(typing(Key::C, CTRL | ALT))), C::PassThrough);
}

#[test]
fn v_while_editing_copies_the_size() {
    let hidden_loupe = OverlayKeyContext {
        loupe_visible: false,
        ..editing(Key::V, NONE)
    };

    assert_eq!(route(editing(Key::V, NONE)), C::CopySize);
    assert_eq!(route(hidden_loupe), C::CopySize);
}

#[test]
fn v_while_selecting_typing_or_dragging_is_not_the_size_copy() {
    assert_eq!(route(selecting(Key::V, NONE)), C::None);
    assert_eq!(route(typing(Key::V, NONE)), C::PassThrough);
    assert_eq!(route(dragging(editing(Key::V, NONE))), C::None);
}

#[test]
fn chorded_v_is_not_the_size_copy() {
    for modifiers in [CTRL, SHIFT] {
        assert_ne!(
            route(editing(Key::V, modifiers)),
            C::CopySize,
            "{modifiers:?}"
        );
    }
}

#[test]
fn space_while_editing_toggles_the_toolbar() {
    let repeat = OverlayKeyContext {
        is_repeat: true,
        ..editing(Key::Space, NONE)
    };

    assert_eq!(route(editing(Key::Space, NONE)), C::ToggleToolbar);
    assert_eq!(route(selected(editing(Key::Space, NONE))), C::ToggleToolbar);
    assert_eq!(route(repeat), C::ToggleToolbar);
}

#[test]
fn space_mid_drag_is_not_the_toolbar_toggle() {
    // The held button owns Space: it moves the area instead.
    assert_eq!(route(dragging(editing(Key::Space, NONE))), C::HoldToMove);
}

#[test]
fn space_while_selecting_or_typing_is_not_the_toolbar_toggle() {
    assert_ne!(route(selecting(Key::Space, NONE)), C::ToggleToolbar);
    assert_eq!(route(typing(Key::Space, NONE)), C::PassThrough);
}

#[test]
fn chorded_space_while_editing_does_nothing() {
    for modifiers in [SHIFT, CTRL] {
        assert_eq!(
            route(editing(Key::Space, modifiers)),
            C::None,
            "{modifiers:?}"
        );
    }
}

#[test]
fn ctrl_insert_moved_from_copy_to_pin_pins() {
    let bindings = rebound(cs::COPY, &["Ctrl+C"]).with_keys(cs::PIN, &["Ctrl+Insert"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::Insert, CTRL)),
        C::Pin
    );
}

// ---------------------------------------------------------------- bindings ---

#[test]
fn from_settings_follows_rebinding_and_disabling() {
    let keys = ShortcutMap::from_settings(&AppSettings {
        undo_hotkey: "Ctrl+Alt+Z".into(),
        redo_hotkey: String::new(),
        ..AppSettings::default()
    });
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(router.route(&editing(Key::Z, CTRL | ALT)), C::Undo);
    assert_eq!(router.route(&editing(Key::Z, CTRL)), C::None);
    assert_eq!(router.route(&editing(Key::Y, CTRL)), C::None);
}

#[test]
fn from_settings_leaves_a_bare_letter_gesture_unbound() {
    // A hand-edited settings.json; the Settings window cannot write these.
    let bindings = ShortcutMap::from_settings(&AppSettings {
        copy_hotkey: "C".into(),
        undo_hotkey: "Shift+Z".into(),
        ..AppSettings::default()
    });
    let router = OverlayKeyRouter::new(&bindings);
    let hidden_loupe = OverlayKeyContext {
        loupe_visible: false,
        ..editing(Key::C, NONE)
    };

    assert_eq!(
        bindings.for_id(cs::COPY),
        [ShortcutKey::chord(Key::Insert, CTRL)]
    );
    assert!(bindings.for_id(cs::UNDO).is_empty());
    assert_eq!(router.route(&hidden_loupe), C::None);
    assert_eq!(router.route(&editing(Key::Z, SHIFT)), C::None);
}

#[test]
fn from_settings_reads_the_default_gestures() {
    let bindings = ShortcutMap::from_settings(&AppSettings::default());

    let rows = [
        (cs::UNDO, Key::Z, CTRL),
        (cs::REDO, Key::Y, CTRL),
        (cs::COPY, Key::C, CTRL),
        (cs::SAVE, Key::S, CTRL),
        (cs::QUICK_SAVE, Key::S, CTRL | SHIFT),
        (cs::PIN, Key::T, CTRL),
        (cs::PRINT, Key::P, CTRL),
        (cs::CLEAR_ALL, Key::Z, CTRL | SHIFT),
    ];
    for (id, key, modifiers) in rows {
        assert_eq!(
            bindings.for_id(id).first(),
            Some(&ShortcutKey::chord(key, modifiers)),
            "{id}"
        );
    }
}

#[test]
fn from_settings_follows_the_pin_and_print_gestures() {
    let keys = ShortcutMap::from_settings(&AppSettings {
        pin_hotkey: "Ctrl+Shift+T".into(),
        print_hotkey: String::new(),
        ..AppSettings::default()
    });
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(router.route(&editing(Key::T, CTRL | SHIFT)), C::Pin);
    assert_eq!(router.route(&editing(Key::T, CTRL)), C::None);
    assert_eq!(router.route(&editing(Key::P, CTRL)), C::None);
}

#[test]
fn an_unbound_key_is_left_alone() {
    assert_eq!(route(editing(Key::F7, NONE)), C::None);
}

// ---------------------------------------------------------------- clear all ---

#[test]
fn ctrl_shift_z_mid_drag_does_not_clear() {
    // A drawing or a move owns the annotations until the button is up.
    assert_eq!(route(dragging(editing(Key::Z, CTRL | SHIFT))), C::None);
}

#[test]
fn ctrl_shift_z_while_selecting_does_nothing() {
    assert_eq!(route(selecting(Key::Z, CTRL | SHIFT)), C::None);
}

#[test]
fn a_redo_bound_to_ctrl_shift_z_wins_over_clear_all() {
    let bindings = rebound(cs::REDO, &["Ctrl+Shift+Z"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::Z, CTRL | SHIFT)),
        C::Redo
    );
}

#[test]
fn from_settings_follows_the_clear_all_gesture() {
    let rebound_keys = ShortcutMap::from_settings(&AppSettings {
        clear_all_hotkey: "Ctrl+Shift+Delete".into(),
        ..AppSettings::default()
    });
    let disabled_keys = ShortcutMap::from_settings(&AppSettings {
        clear_all_hotkey: String::new(),
        ..AppSettings::default()
    });
    let rebound = OverlayKeyRouter::new(&rebound_keys);
    let disabled = OverlayKeyRouter::new(&disabled_keys);

    assert_eq!(
        rebound.route(&editing(Key::Delete, CTRL | SHIFT)),
        C::ClearAll
    );
    assert_eq!(rebound.route(&editing(Key::Z, CTRL | SHIFT)), C::None);
    assert_eq!(disabled.route(&editing(Key::Z, CTRL | SHIFT)), C::None);
}

// ---------------------------------------------------------------- annotation arrows ---

#[test]
fn arrows_with_an_annotation_selected_move_the_annotation() {
    for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
        let ctx = selected(editing(key, NONE));
        let repeat = OverlayKeyContext {
            is_repeat: true,
            ..ctx.clone()
        };

        assert_eq!(route(ctx), C::MoveAnnotation, "{key:?}");
        assert_eq!(route(repeat), C::MoveAnnotation, "{key:?}");
    }
}

#[test]
fn arrows_with_an_annotation_selected_mid_drag_do_nothing() {
    assert_eq!(route(dragging(selected(editing(Key::Left, NONE)))), C::None);
}

// ---------------------------------------------------------------- tool letters ---

#[test]
fn tool_letters_while_editing_switch_the_tool() {
    for key in [Key::T, Key::B, Key::M, Key::E] {
        assert_eq!(route(editing(key, NONE)), C::SelectTool, "{key:?}");
    }
}

#[test]
fn chorded_tool_letters_are_not_tool_switches() {
    for modifiers in [SHIFT, ALT] {
        assert_ne!(
            route(editing(Key::B, modifiers)),
            C::SelectTool,
            "{modifiers:?}"
        );
    }
}

#[test]
fn tool_letters_while_selecting_typing_or_dragging_do_not_switch_tools() {
    assert_eq!(route(selecting(Key::T, NONE)), C::None);
    assert_eq!(route(typing(Key::T, NONE)), C::PassThrough);
    assert_eq!(route(dragging(editing(Key::T, NONE))), C::None);
}

#[test]
fn an_unmapped_letter_while_editing_does_nothing() {
    assert_eq!(route(editing(Key::J, NONE)), C::None);
}

// ---------------------------------------------------------------- digits ---

#[test]
fn ctrl_digits_switch_the_tool() {
    for key in [Key::D0, Key::D1, Key::D2, Key::D9, Key::NumPad3] {
        assert_eq!(route(editing(key, CTRL)), C::SelectTool, "{key:?}");
    }
}

#[test]
fn digits_1_and_2_without_ctrl_step_the_pen_size() {
    let rows = [
        (Key::D1, C::PenSizeDown),
        (Key::NumPad1, C::PenSizeDown),
        (Key::D2, C::PenSizeUp),
        (Key::NumPad2, C::PenSizeUp),
    ];
    for (key, expected) in rows {
        assert_eq!(route(editing(key, NONE)), expected, "{key:?}");
    }
}

#[test]
fn other_digits_without_ctrl_do_nothing() {
    for key in [Key::D3, Key::D0] {
        assert_eq!(route(editing(key, NONE)), C::None, "{key:?}");
    }
}

#[test]
fn digits_while_selecting_do_nothing() {
    for (key, modifiers) in [(Key::D1, NONE), (Key::D1, CTRL)] {
        assert_eq!(
            route(selecting(key, modifiers)),
            C::None,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn digits_mid_drag_do_nothing() {
    assert_eq!(route(dragging(editing(Key::D2, NONE))), C::None);
    assert_eq!(route(dragging(editing(Key::D2, CTRL))), C::None);
}

#[test]
fn digits_while_typing_are_typing() {
    assert_eq!(route(typing(Key::D1, NONE)), C::PassThrough);
    assert_eq!(route(typing(Key::D1, CTRL)), C::PassThrough);
}

#[test]
fn a_gesture_bound_to_ctrl_digit_wins_over_the_tool_switch() {
    let bindings = rebound(cs::SAVE, &["Ctrl+1"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::D1, CTRL)),
        C::Save
    );
}

// ---------------------------------------------------------------- Tab / Ctrl+Tab ---

#[test]
fn tab_with_a_tool_that_has_variants_toggles_the_variant() {
    for tool in [
        ToolKind::Shape,
        ToolKind::Line,
        ToolKind::Blur,
        ToolKind::Magnify,
    ] {
        let ctx = with_tool(editing(Key::Tab, NONE), tool);

        assert_eq!(route(ctx), C::ToggleToolVariant, "{tool:?}");
    }
}

#[test]
fn tab_with_a_tool_without_variants_is_left_alone() {
    for tool in [ToolKind::None, ToolKind::MarkerPen, ToolKind::Text] {
        let ctx = with_tool(editing(Key::Tab, NONE), tool);

        assert_eq!(route(ctx), C::None, "{tool:?}");
    }
}

#[test]
fn ctrl_tab_cycles_to_the_next_tool_and_ctrl_shift_tab_to_the_previous() {
    assert_eq!(route(editing(Key::Tab, CTRL)), C::NextTool);
    assert_eq!(route(editing(Key::Tab, CTRL | SHIFT)), C::PreviousTool);
}

#[test]
fn ctrl_tab_while_selecting_or_mid_drag_does_nothing() {
    assert_eq!(route(selecting(Key::Tab, CTRL)), C::None);
    assert_eq!(route(dragging(editing(Key::Tab, CTRL))), C::None);
}

#[test]
fn shift_tab_is_not_a_variant_toggle() {
    let ctx = with_tool(editing(Key::Tab, SHIFT), ToolKind::Shape);

    assert_eq!(route(ctx), C::None);
}

// ---------------------------------------------------------------- Alt+C ---

#[test]
fn alt_c_while_editing_picks_the_screen_colour() {
    assert_eq!(route(editing(Key::C, ALT)), C::PickColor);
}

#[test]
fn alt_c_while_selecting_or_mid_drag_does_nothing() {
    assert_eq!(route(selecting(Key::C, ALT)), C::None);
    assert_eq!(route(dragging(editing(Key::C, ALT))), C::None);
}

#[test]
fn ctrl_alt_c_is_still_copy_as_file_not_the_colour_pick() {
    assert_eq!(route(editing(Key::C, CTRL | ALT)), C::CopyAsFile);
}

// ---------------------------------------------------------------- typed characters ---

#[test]
fn brackets_while_editing_step_the_pen_size() {
    for (text, expected) in [("[", C::PenSizeDown), ("]", C::PenSizeUp)] {
        assert_eq!(
            route_text(text, editing(Key::None, NONE)),
            expected,
            "{text}"
        );
    }
}

#[test]
fn brackets_match_by_character_whatever_modifiers_typed_them() {
    // Ctrl+Alt is AltGr: how a German or French keyboard types a bracket.
    for modifiers in [CTRL | ALT, SHIFT] {
        assert_eq!(
            route_text("]", editing(Key::None, modifiers)),
            C::PenSizeUp,
            "{modifiers:?}"
        );
    }
}

#[test]
fn brackets_while_typing_or_in_the_font_list_are_left_to_the_control() {
    assert_eq!(route_text("[", typing(Key::None, NONE)), C::PassThrough);
    assert_eq!(
        route_text("[", drop_down(editing(Key::None, NONE))),
        C::PassThrough
    );
}

#[test]
fn brackets_while_selecting_or_mid_drag_do_nothing() {
    assert_eq!(route_text("[", selecting(Key::None, NONE)), C::None);
    assert_eq!(route_text("]", dragging(editing(Key::None, NONE))), C::None);
}

#[test]
fn other_text_is_not_a_shortcut() {
    for text in ["a", "1", ""] {
        assert_eq!(
            route_text(text, editing(Key::None, NONE)),
            C::None,
            "{text:?}"
        );
    }
}

// ---------------------------------------------------------------- number marker ---

fn numbering() -> OverlayKeyContext {
    with_tool(editing(Key::None, NONE), ToolKind::Number)
}

#[test]
fn plus_and_minus_with_the_number_tool_change_the_next_number() {
    for (text, expected) in [("+", C::NumberUp), ("=", C::NumberUp), ("-", C::NumberDown)] {
        assert_eq!(route_text(text, numbering()), expected, "{text}");
    }
}

#[test]
fn plus_and_minus_match_by_character_whatever_modifiers_typed_them() {
    // Shift: + over = on a US keyboard; Ctrl+Alt: AltGr.
    for modifiers in [SHIFT, CTRL | ALT] {
        let ctx = OverlayKeyContext {
            modifiers,
            ..numbering()
        };

        assert_eq!(route_text("+", ctx), C::NumberUp, "{modifiers:?}");
    }
}

#[test]
fn plus_and_minus_with_another_tool_do_nothing() {
    for tool in [ToolKind::Shape, ToolKind::None] {
        let ctx = with_tool(editing(Key::None, NONE), tool);

        assert_eq!(route_text("+", ctx), C::None, "{tool:?}");
    }
}

#[test]
fn plus_and_minus_while_typing_selecting_or_mid_drag_are_not_the_number_keys() {
    let typing_ctx = OverlayKeyContext {
        text_box_active: true,
        ..numbering()
    };
    let selecting_ctx = OverlayKeyContext {
        phase: OverlayPhase::Selecting,
        ..numbering()
    };

    assert_eq!(route_text("+", typing_ctx), C::PassThrough);
    assert_eq!(route_text("+", selecting_ctx), C::None);
    assert_eq!(route_text("-", dragging(numbering())), C::None);
}

#[test]
fn brackets_with_the_number_tool_still_step_its_size() {
    assert_eq!(route_text("]", numbering()), C::PenSizeUp);
}

// ---------------------------------------------------------------- annotation copy ---

#[test]
fn ctrl_shift_c_with_an_annotation_selected_copies_it() {
    assert_eq!(
        route(selected(editing(Key::C, CTRL | SHIFT))),
        C::CopyAnnotation
    );
}

#[test]
fn ctrl_shift_c_with_nothing_selected_does_nothing() {
    assert_eq!(route(editing(Key::C, CTRL | SHIFT)), C::None);
}

#[test]
fn ctrl_shift_v_pastes_the_copied_annotation() {
    assert_eq!(route(editing(Key::V, CTRL | SHIFT)), C::PasteAnnotation);
}

#[test]
fn annotation_copy_and_paste_while_selecting_typing_or_mid_drag_do_nothing() {
    assert_eq!(route(selecting(Key::V, CTRL | SHIFT)), C::None);
    assert_eq!(route(typing(Key::V, CTRL | SHIFT)), C::PassThrough);
    assert_eq!(
        route(declined(typing(Key::C, CTRL | SHIFT))),
        C::PassThrough
    );
    assert_eq!(
        route(dragging(selected(editing(Key::C, CTRL | SHIFT)))),
        C::None
    );
}

#[test]
fn ctrl_c_and_ctrl_v_are_not_the_annotation_copy() {
    assert_eq!(route(selected(editing(Key::C, CTRL))), C::Copy);
    assert_eq!(route(editing(Key::V, CTRL)), C::None);
}

#[test]
fn a_gesture_bound_to_ctrl_shift_c_wins_over_the_annotation_copy() {
    let bindings = rebound(cs::COPY, &["Ctrl+Shift+C"]);
    let ctx = selected(editing(Key::C, CTRL | SHIFT));

    assert_eq!(OverlayKeyRouter::new(&bindings).route(&ctx), C::Copy);
}

// ---------------------------------------------------------------- line strip ---

fn stripping(key: Key, modifiers: ModifierKeys) -> OverlayKeyContext {
    OverlayKeyContext {
        tool: ToolKind::Line,
        line_strip_active: true,
        ..editing(key, modifiers)
    }
}

#[test]
fn esc_while_drawing_a_line_strip_finishes_it_before_deselecting() {
    assert_eq!(
        route(selected(stripping(Key::Escape, NONE))),
        C::FinishLineStrip
    );
}

#[test]
fn enter_while_drawing_a_line_strip_finishes_it_not_the_enter_action() {
    assert_eq!(route(stripping(Key::Enter, NONE)), C::FinishLineStrip);
}

#[test]
fn chorded_enter_while_drawing_a_line_strip_does_not_finish_it() {
    assert_ne!(route(stripping(Key::Enter, CTRL)), C::FinishLineStrip);
}

#[test]
fn other_keys_while_drawing_a_line_strip_keep_their_meaning() {
    assert_eq!(route(stripping(Key::Z, CTRL)), C::Undo);
    assert_eq!(route(stripping(Key::Tab, NONE)), C::ToggleToolVariant);
}

#[test]
fn esc_and_enter_without_a_line_strip_are_unchanged() {
    let line = with_tool(editing(Key::Escape, NONE), ToolKind::Line);
    let enter = OverlayKeyContext {
        key: Key::Enter,
        ..line.clone()
    };

    assert_eq!(route(line), C::ConfirmClose);
    assert_eq!(route(enter), C::RunEnterAction);
}

// ---------------------------------------------------------------- snip context ---

#[test]
fn r_steps_back_to_the_last_snips_area_in_either_phase() {
    for phase in BOTH_PHASES {
        assert_eq!(
            route(in_phase(phase, Key::R, NONE)),
            C::PreviousRegion,
            "{phase:?}"
        );
    }
}

#[test]
fn shift_r_steps_the_other_way() {
    for phase in BOTH_PHASES {
        assert_eq!(
            route(in_phase(phase, Key::R, SHIFT)),
            C::NextRegion,
            "{phase:?}"
        );
    }
}

#[test]
fn f5_refreshes_the_screenshot_in_either_phase() {
    for phase in BOTH_PHASES {
        assert_eq!(
            route(in_phase(phase, Key::F5, NONE)),
            C::RefreshScreenshot,
            "{phase:?}"
        );
    }
}

#[test]
fn f5_held_down_keeps_refreshing() {
    for phase in BOTH_PHASES {
        let ctx = OverlayKeyContext {
            is_repeat: true,
            ..in_phase(phase, Key::F5, NONE)
        };

        assert_eq!(route(ctx), C::RefreshScreenshot, "{phase:?}");
    }
}

#[test]
fn chorded_snip_keys_are_not_bound() {
    let rows = [
        (Key::R, CTRL),
        (Key::R, ALT),
        (Key::F5, SHIFT),
        (Key::F5, CTRL),
    ];
    for (key, modifiers) in rows {
        assert_eq!(
            route(selecting(key, modifiers)),
            C::None,
            "{key:?} {modifiers:?}"
        );
        assert_eq!(
            route(editing(key, modifiers)),
            C::None,
            "{key:?} {modifiers:?}"
        );
    }
}

#[test]
fn snip_keys_mid_drag_do_nothing() {
    for phase in BOTH_PHASES {
        assert_eq!(
            route(dragging(in_phase(phase, Key::R, NONE))),
            C::None,
            "{phase:?}"
        );
        assert_eq!(
            route(dragging(in_phase(phase, Key::F5, NONE))),
            C::None,
            "{phase:?}"
        );
    }
}

#[test]
fn snip_keys_while_typing_are_typing() {
    assert_eq!(route(typing(Key::R, NONE)), C::PassThrough);
    assert_eq!(route(typing(Key::F5, NONE)), C::PassThrough);
}

#[test]
fn r_with_the_number_tool_is_still_the_last_area() {
    let ctx = with_tool(editing(Key::R, NONE), ToolKind::Number);

    assert_eq!(route(ctx), C::PreviousRegion);
}

#[test]
fn a_gesture_bound_to_f5_wins_while_editing() {
    let bindings = rebound(cs::SAVE, &["F5"]);

    assert_eq!(
        OverlayKeyRouter::new(&bindings).route(&editing(Key::F5, NONE)),
        C::Save
    );
}

const SNIP_CHARACTERS: [(&str, OverlayCommand); 4] = [
    ("`", C::ToggleCursor),
    ("!", C::ToggleCursor),
    (",", C::HistoryPrevious),
    (".", C::HistoryNext),
];

#[test]
fn snip_context_characters_while_selecting() {
    for (text, expected) in SNIP_CHARACTERS {
        assert_eq!(
            route_text(text, selecting(Key::None, NONE)),
            expected,
            "{text}"
        );
    }
}

#[test]
fn snip_context_characters_while_editing() {
    for (text, expected) in SNIP_CHARACTERS {
        assert_eq!(
            route_text(text, editing(Key::None, NONE)),
            expected,
            "{text}"
        );
    }
}

#[test]
fn exclamation_mark_matches_by_character_whatever_modifiers_typed_it() {
    // Shift: ! over 1 on a US keyboard; none: ! has a key of its own on a French one;
    // Ctrl+Alt: AltGr.
    for modifiers in [SHIFT, NONE, CTRL | ALT] {
        assert_eq!(
            route_text("!", selecting(Key::None, modifiers)),
            C::ToggleCursor,
            "{modifiers:?}"
        );
    }
}

#[test]
fn snip_context_characters_with_the_number_tool_keep_their_meaning() {
    assert_eq!(route_text(".", numbering()), C::HistoryNext);
    assert_eq!(route_text("!", numbering()), C::ToggleCursor);
}

#[test]
fn snip_context_characters_while_typing_or_in_the_font_list_are_left_to_the_control() {
    assert_eq!(route_text(",", typing(Key::None, NONE)), C::PassThrough);
    assert_eq!(
        route_text("`", drop_down(editing(Key::None, NONE))),
        C::PassThrough
    );
}

#[test]
fn snip_context_characters_mid_drag_do_nothing() {
    for phase in BOTH_PHASES {
        let ctx = dragging(in_phase(phase, Key::None, NONE));

        assert_eq!(route_text(",", ctx.clone()), C::None, "{phase:?}");
        assert_eq!(route_text("`", ctx), C::None, "{phase:?}");
    }
}

#[test]
fn digit_1_is_still_the_pen_size_not_the_cursor_toggle() {
    assert_eq!(route(editing(Key::D1, NONE)), C::PenSizeDown);
    assert_eq!(route(editing(Key::D1, SHIFT)), C::None); // types "!" instead
}

// ---------------------------------------------------------------- rebinding ---

/// A context in which `action` can run, for checking that its keys reach it: the first of its
/// phases, with the loupe up, an annotation selected and a tool that has what the action needs.
fn context_for(action: &ShortcutAction) -> OverlayKeyContext {
    let tool = if action.id == cs::TOOL_VARIANT {
        ToolKind::Shape
    } else {
        ToolKind::Number
    };
    let ctx = OverlayKeyContext {
        has_selection: true,
        has_detected_area: false,
        tool,
        ..editing(Key::None, NONE)
    };
    if action.contexts.contains(ShortcutContexts::EDITING) {
        return ctx;
    }
    if action.contexts.contains(ShortcutContexts::SELECTING) {
        return OverlayKeyContext {
            phase: OverlayPhase::Selecting,
            has_detected_area: true,
            ..ctx
        };
    }
    if action.contexts.contains(ShortcutContexts::EDITING_DRAG) {
        return dragging(ctx);
    }
    OverlayKeyContext {
        phase: OverlayPhase::Selecting,
        dragging: true,
        ..ctx
    }
}

fn press(router: OverlayKeyRouter<'_>, key: ShortcutKey, ctx: OverlayKeyContext) -> OverlayRoute {
    match key.kind() {
        ShortcutKeyKind::Chord => router.resolve_key(&OverlayKeyContext {
            key: key.key(),
            modifiers: key.modifiers(),
            ..ctx
        }),
        ShortcutKeyKind::Character => router.resolve_text(&key.character().to_string(), &ctx),
        ShortcutKeyKind::Tap => router.resolve_tap(key.modifiers(), &ctx),
    }
}

#[test]
fn every_default_key_reaches_its_own_action() {
    for action in all().iter().filter(|a| a.area == ShortcutArea::Capture) {
        for &key in action.default_keys() {
            let route = press(router(), key, context_for(action));

            assert_eq!(
                route.action.map(|a| a.id),
                Some(action.id),
                "{key} should run {}",
                action.id
            );
        }
    }
}

#[test]
fn a_rebound_key_runs_the_action_and_the_old_key_no_longer() {
    let keys = rebound(cs::REFRESH, &["F6"]);
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(router.route(&editing(Key::F6, NONE)), C::RefreshScreenshot);
    assert_eq!(router.route(&editing(Key::F5, NONE)), C::None);
}

#[test]
fn a_rebound_move_key_still_tells_its_direction() {
    let keys = rebound(cs::MOVE_LEFT, &["J"]);

    let route = OverlayKeyRouter::new(&keys).resolve_key(&editing(Key::J, NONE));

    assert_eq!(route.command, C::MoveRegion);
    assert_eq!(
        route.action.and_then(|a| a.canonical),
        Some(KeyChord::new(Key::Left, NONE))
    );
}

#[test]
fn a_rebound_tool_key_picks_its_tool() {
    let keys = rebound(cs::TOOL_HIGHLIGHTER, &["H"]);

    let route = OverlayKeyRouter::new(&keys).resolve_key(&editing(Key::H, NONE));

    assert_eq!(route.command, C::SelectTool);
    assert_eq!(
        route.action.and_then(|a| a.tool),
        Some(ToolKind::Highlighter)
    );
}

#[test]
fn a_gesture_can_take_a_character() {
    let keys = rebound(cs::UNDO, &["/"]);

    assert_eq!(
        OverlayKeyRouter::new(&keys).route_text("/", &editing(Key::None, NONE)),
        C::Undo
    );
}

#[test]
fn a_character_gesture_never_fires_while_typing() {
    let keys = rebound(cs::UNDO, &["/"]);

    assert_eq!(
        OverlayKeyRouter::new(&keys).route_text("/", &typing(Key::None, NONE)),
        C::PassThrough
    );
}

#[test]
fn a_tap_can_be_rebound_and_frees_the_old_one() {
    let keys = rebound(cs::COLOR_FORMAT, &["Ctrl"]).with_keys(cs::COPY_COLOR, &["X"]);
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(
        router.route_tap(CTRL, &selecting(Key::LeftCtrl, NONE)),
        C::CycleLoupeFormat
    );
    assert_eq!(
        router.route_tap(SHIFT, &selecting(Key::LeftShift, NONE)),
        C::None
    );
    assert_eq!(router.route(&selecting(Key::X, NONE)), C::CopyLoupeColor);
    assert_eq!(router.route(&selecting(Key::C, NONE)), C::None);
}

#[test]
fn an_unbound_action_no_longer_runs() {
    let keys = rebound(cs::DETECT_MODE, &[]);

    assert_eq!(
        OverlayKeyRouter::new(&keys).route(&selecting(Key::Tab, NONE)),
        C::None
    );
}

#[test]
fn esc_with_a_modifier_still_held_still_runs_the_esc_chain() {
    // Shift still down from a Shift+drag square, as Esc always allowed.
    assert_eq!(route(selecting(Key::Escape, SHIFT)), C::Close);
    assert_eq!(
        route(dragging(selected(editing(Key::Escape, SHIFT)))),
        C::Deselect
    );
    assert_eq!(route(editing(Key::Escape, CTRL)), C::ConfirmClose);
}

#[test]
fn esc_with_a_modifier_is_the_chain_only_while_esc_is_its_key() {
    let keys = rebound(cs::ESCAPE, &["Q"]);
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(router.route(&selecting(Key::Escape, SHIFT)), C::None);
    assert_eq!(router.route(&selecting(Key::Q, NONE)), C::Close);
}

#[test]
fn delete_with_a_modifier_still_deletes_the_selection() {
    for modifiers in [CTRL, SHIFT] {
        assert_eq!(
            route(selected(editing(Key::Delete, modifiers))),
            C::DeleteSelected,
            "{modifiers:?}"
        );
    }
}

#[test]
fn a_character_with_ctrl_is_matched_by_the_character_its_key_types() {
    let keys = rebound(cs::NUMBER_UP, &["Ctrl+="]);
    let ctx = OverlayKeyContext {
        key: Key::OemPlus,
        modifiers: CTRL,
        text: Some("=".into()),
        ..numbering()
    };

    assert_eq!(OverlayKeyRouter::new(&keys).route(&ctx), C::NumberUp);
}

#[test]
fn a_plain_character_waits_for_the_typed_character_so_shifted_keys_stay_apart() {
    // Shift+, types "<" on a US layout: it must not step the history as "," does.
    let shifted = OverlayKeyContext {
        text: Some(",".into()),
        ..editing(Key::OemComma, SHIFT)
    };
    let plain = OverlayKeyContext {
        text: Some(",".into()),
        ..editing(Key::OemComma, NONE)
    };

    assert_eq!(route(shifted), C::None);
    assert_eq!(route(plain), C::None);
    assert_eq!(
        route_text(",", editing(Key::None, NONE)),
        C::HistoryPrevious
    );
}

#[test]
fn a_hold_to_move_on_a_character_is_let_go_by_the_key_that_types_it() {
    let keys = rebound(cs::HOLD_TO_MOVE, &[";"]);
    let router = OverlayKeyRouter::new(&keys);

    assert!(router.releases(&[cs::HOLD_TO_MOVE], Key::OemSemicolon, Some(";")));
    assert!(!router.releases(&[cs::HOLD_TO_MOVE], Key::OemQuotes, Some("'")));
}

#[test]
fn a_rebound_hold_to_move_is_let_go_by_its_own_key() {
    let keys = rebound(cs::HOLD_TO_MOVE, &["Q"]);
    let router = OverlayKeyRouter::new(&keys);

    assert_eq!(
        router.route(&dragging(selecting(Key::Q, NONE))),
        C::HoldToMove
    );
    assert!(router.releases(&[cs::HOLD_TO_MOVE], Key::Q, None));
    assert!(!router.releases(&[cs::HOLD_TO_MOVE], Key::Space, None));
}

#[test]
fn the_default_keys_let_go_as_before() {
    assert!(router().releases(&[cs::HOLD_TO_MOVE], Key::Space, None));
    assert!(router().releases(&cs::MOVES, Key::Left, None));
    assert!(!router().releases(&cs::MOVES, Key::W, None));
}
