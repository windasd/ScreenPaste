//! Keyboard handling for the capture overlay (C# `CaptureOverlayWindow.Keyboard.cs`). Which
//! command a key runs is decided by the pure [`OverlayKeyRouter`] from the user's keys
//! ([`ShortcutMap`], read once per capture); this half builds its context from the window
//! state and executes the result, taking a direction or a tool from the action whose key was
//! pressed.
//!
//! Keys arrive as WM_KEYDOWN; the layout-dependent ones ([ ] + - ` ! , .) go by the
//! character they type (WM_CHAR), which only counts for keys no key-down claimed. A modifier
//! pressed and released on its own is a tap (Shift: loupe colour format, Alt: guide lines).
//! While a text annotation is typed the box sees the keys first; the gestures it leaves
//! (Ctrl+S) still run. The IME is off for the overlay so letters arrive as keys; the text box
//! turns it back on.

use screenpaste_core::capture::overlay_key_router::{
    OverlayCommand, OverlayKeyContext, OverlayKeyRouter, OverlayPhase, OverlayRoute,
};
use screenpaste_core::editor::output_action::OutputAction;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::input::key_input_normalizer;
use screenpaste_core::input::modifier_tap_tracker::ModifierTapTracker;
use screenpaste_core::settings::app_settings::AppSettings;
use screenpaste_core::settings::shortcut_actions::capture_shortcuts as cs;
use screenpaste_core::settings::shortcut_map::ShortcutMap;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::Ime::ImmGetVirtualKey;

use super::{Overlay, Phase, any_button_down, left_button_down};
use crate::app;
use crate::win as platform;

/// The keyboard's state across key events.
pub(super) struct KeyState {
    /// The user's keys, read once per capture (they also label the toolbar's tooltips).
    pub map: ShortcutMap,
    pub taps: ModifierTapTracker,
    /// The last key down ran a command: the character it types is not a key of its own.
    swallow_char: bool,
    /// The last key down was an auto-repeat (its typed character too).
    repeating: bool,
    /// Auto-repeats of the held cursor-nudge key.
    pub nudge_repeat: i32,
    /// Whether the IME is on for the overlay (only while typing).
    ime_on: bool,
    /// The high half of a surrogate pair WM_CHAR delivered (an emoji, CJK Extension B).
    pending_high: Option<u16>,
}

impl KeyState {
    pub fn new(settings: &AppSettings) -> KeyState {
        KeyState {
            map: ShortcutMap::from_settings(settings),
            taps: ModifierTapTracker::new(),
            swallow_char: false,
            repeating: false,
            nudge_repeat: 0,
            ime_on: false,
            pending_high: None,
        }
    }
}

/// One UTF-16 unit of WM_CHAR after `pending` (a high surrogate waiting for its pair): the
/// unit still waiting, and the character completed, if any. A lone half is dropped.
fn combine_utf16(pending: Option<u16>, unit: u16) -> (Option<u16>, Option<char>) {
    match (pending, unit) {
        (_, 0xD800..=0xDBFF) => (Some(unit), None),
        (Some(high), 0xDC00..=0xDFFF) => (
            None,
            char::decode_utf16([high, unit]).next().and_then(Result::ok),
        ),
        (_, 0xDC00..=0xDFFF) => (None, None),
        (_, u) => (None, char::from_u32(u32::from(u))),
    }
}

fn is_alt(key: Key) -> bool {
    matches!(key, Key::LeftAlt | Key::RightAlt)
}

/// The commands an open line strip survives: nothing at all, the cursor and loupe keys, and
/// the line's own width, arrowhead and colour keys and the toolbar toggle, whose changes the
/// strip then shows.
fn keeps_line_strip(command: OverlayCommand) -> bool {
    use OverlayCommand as C;
    matches!(
        command,
        C::None
            | C::PassThrough
            | C::NudgeCursor
            | C::HoldToMove
            | C::CopyLoupeColor
            | C::CycleLoupeFormat
            | C::PenSizeDown
            | C::PenSizeUp
            | C::ToggleToolVariant
            | C::PickColor
            | C::ToggleToolbar
    )
}

impl Overlay {
    /// The key a WM_KEYDOWN / WM_KEYUP stands for (an IME-processed key's own).
    fn effective_key(&self, vk: u32) -> (Key, bool) {
        let raw = Key::from_vk(vk);
        let ime_key = if raw == Key::ImeProcessed {
            // SAFETY: asking the IME about our own window's current message.
            Key::from_vk(unsafe { ImmGetVirtualKey(self.hwnd) })
        } else {
            Key::None
        };
        (
            key_input_normalizer::effective(raw, Key::None, ime_key),
            raw == Key::ImeProcessed,
        )
    }

    /// WM_KEYDOWN / WM_SYSKEYDOWN; false leaves the key unhandled.
    pub(super) fn on_key_down(&mut self, vk: u32, lparam: LPARAM) -> bool {
        let (key, ime) = self.effective_key(vk);
        let is_repeat = (lparam.0 >> 30) & 1 == 1;
        self.keys.repeating = is_repeat;
        let modifiers = platform::modifiers();
        self.keys.taps.key_down(key, modifiers, any_button_down());
        if self.toolbar.as_ref().is_some_and(|t| t.drop_down_open()) {
            // The font list takes the arrows, Enter and Esc.
            let action = self.toolbar.as_mut().and_then(|t| t.drop_down_key(key));
            if let Some(action) = action {
                self.on_toolbar(action);
            }
            self.keys.swallow_char = true;
            self.refresh();
            return true;
        }
        let ctx = OverlayKeyContext {
            key,
            text: platform::key_text(key),
            is_repeat,
            ime_processed: ime,
            ..self.state_context()
        };
        let route = OverlayKeyRouter::new(&self.keys.map).resolve_key(&ctx);
        let mut handled = self.run_key_command(route, &ctx);
        if !handled && key == Key::V && modifiers == ModifierKeys::CONTROL {
            handled = self.paste_sticker(); // an image on the clipboard becomes a sticker
        }
        if !handled && route.command == OverlayCommand::PassThrough && !ime {
            handled = self.text_box_key(key, modifiers);
            if !handled && self.editor.text.is_some() {
                let declined = OverlayKeyContext {
                    text_box_declined: true,
                    ..ctx
                };
                let route = OverlayKeyRouter::new(&self.keys.map).resolve_key(&declined);
                handled = self.run_key_command(route, &declined);
            }
        }
        self.keys.swallow_char = handled;
        self.refresh();
        // Alt and F10 are always taken: they must never put the window in menu mode, which
        // would eat the next key (WM_SYSKEYUP is handled for the same reason).
        handled || is_alt(key) || key == Key::F10
    }

    /// WM_KEYUP / WM_SYSKEYUP: the end of a hold, a held move, or a modifier tap.
    pub(super) fn on_key_up(&mut self, vk: u32) {
        let (key, _) = self.effective_key(vk);
        let layout_text = platform::key_text(key);
        let router = OverlayKeyRouter::new(&self.keys.map);
        let ends_hold = router.releases(&[cs::HOLD_TO_MOVE], key, layout_text.as_deref());
        let ends_moves = router.releases(&cs::MOVES, key, layout_text.as_deref());
        if ends_hold {
            self.space_held = false;
        }
        if ends_moves {
            self.editor.commit_nudge(); // a held move key's moves: one undo step
        }
        let tapped = self.keys.taps.key_up(key);
        // A key's own character comes before its release: past it, a WM_CHAR is not its.
        self.keys.swallow_char = false;
        // A held key's restyles (1 / 2, Tab) end as one undo step.
        self.editor.history.seal();
        if tapped != ModifierKeys::NONE {
            let ctx = OverlayKeyContext {
                key,
                ..self.state_context()
            };
            let route = OverlayKeyRouter::new(&self.keys.map).resolve_tap(tapped, &ctx);
            self.run_key_command(route, &ctx);
        }
        self.refresh();
    }

    /// WM_CHAR delivers UTF-16 code units: a character outside the BMP comes as two.
    pub(super) fn on_char_unit(&mut self, unit: u16) {
        let (pending, c) = combine_utf16(self.keys.pending_high.take(), unit);
        self.keys.pending_high = pending;
        if let Some(c) = c {
            self.on_char(c);
        }
    }

    /// WM_CHAR: typing in the text box, or a layout-dependent key's character.
    fn on_char(&mut self, c: char) {
        if std::mem::take(&mut self.keys.swallow_char) || c.is_control() {
            return; // claimed by its key down; Ctrl chords type control characters
        }
        if self.editor.text.is_some() {
            self.editor.type_char(c);
            self.refresh();
            return;
        }
        let ctx = OverlayKeyContext {
            is_repeat: self.keys.repeating,
            ..self.state_context()
        };
        let route = OverlayKeyRouter::new(&self.keys.map).resolve_text(&c.to_string(), &ctx);
        self.run_key_command(route, &ctx);
        self.refresh();
    }

    /// A key the text box handles itself (Backspace, the arrows, Shift+Enter, Ctrl+V).
    fn text_box_key(&mut self, key: Key, modifiers: ModifierKeys) -> bool {
        let Some(t) = &mut self.editor.text else {
            return false;
        };
        if modifiers == ModifierKeys::CONTROL && key == Key::Z {
            return t.undo_typing(); // nothing left: the overlay's undo
        }
        if modifiers == ModifierKeys::CONTROL && key == Key::V {
            if let Some(crate::win::clipboard::ClipContent::Text(text)) =
                crate::win::clipboard::read(Some(self.hwnd))
            {
                t.insert(&text.replace("\r\n", "\n"));
            }
            return true;
        }
        if modifiers.intersects(ModifierKeys::CONTROL | ModifierKeys::ALT) {
            return false;
        }
        t.key(key, modifiers.contains(ModifierKeys::SHIFT))
    }

    /// The overlay's state as the router sees it, without a key.
    fn state_context(&self) -> OverlayKeyContext {
        OverlayKeyContext {
            phase: match self.phase {
                Phase::Selecting => OverlayPhase::Selecting,
                Phase::Editing => OverlayPhase::Editing,
            },
            modifiers: platform::modifiers(),
            text_box_active: self.editor.text.is_some(),
            drop_down_open: self.toolbar.as_ref().is_some_and(|t| t.drop_down_open()),
            loupe_visible: self.loupe.visible,
            has_selection: self.editor.selected.is_some(),
            framed_source_dragging: self.editor.reshaping(),
            dragging: left_button_down(),
            has_detected_area: self.phase == Phase::Selecting && self.detect.rect.is_some(),
            tool: self.editor.editing_tool(),
            line_strip_active: self.editor.strip.is_some(),
            ..OverlayKeyContext::default()
        }
    }

    /// Execute a routed command; false leaves the key unhandled. A directional command reads
    /// its direction (and grow or shrink) from the key the action stands for, whichever key
    /// the user bound to it; the auto-repeat comes from the key really pressed.
    fn run_key_command(&mut self, route: OverlayRoute, pressed: &OverlayKeyContext) -> bool {
        use OverlayCommand as C;
        let command = route.command;
        let ctx = match route.action.and_then(|a| a.canonical) {
            Some(c) => OverlayKeyContext {
                key: c.key,
                modifiers: c.modifiers,
                ..pressed.clone()
            },
            None => pressed.clone(),
        };
        // A held arrow's moves become one undo step before anything else can happen, and an
        // open line strip is finished before any command that could act on the annotations.
        if command != C::MoveAnnotation {
            self.editor.commit_nudge();
        }
        if !keeps_line_strip(command) {
            self.editor.finish_strip();
        }
        match command {
            C::None | C::PassThrough => return false,
            C::ToggleDetectMode => self.toggle_detect_mode(),
            C::CycleScreenArea => self.cycle_screen_area(),
            C::NudgeCursor => self.nudge_cursor(ctx.key, ctx.is_repeat),
            C::AcceptDetected => self.accept_detected(),
            C::HoldToMove => self.space_held = true,
            C::ToggleGuideLines => self.toggle_guide_lines(),
            C::MoveRegion | C::GrowRegion | C::ShrinkRegion => {
                self.nudge_region(ctx.key, ctx.modifiers)
            }
            C::CommitText => self.editor.commit_text(),
            C::CancelFramedDrag => {
                self.editor.cancel_reshape();
            }
            C::Deselect => self.editor.deselect(),
            C::ConfirmClose => self.confirm_close(),
            C::Close => self.close(),
            C::CopyLoupeColor => self.copy_loupe_color(),
            C::CycleLoupeFormat => self.loupe.format = self.loupe.format.next(),
            C::DeleteSelected => {
                self.editor.delete_selected();
            }
            C::Undo => self.editor.undo(),
            C::Redo => self.editor.redo(),
            C::Copy => self.run_output_action(OutputAction::Copy),
            C::Save => self.run_output_action(OutputAction::Save),
            C::QuickSave => self.run_output_action(OutputAction::QuickSave),
            C::Pin => self.run_output_action(OutputAction::Pin),
            C::Print => self.print(),
            C::CopyAsFile => self.copy_as_file(),
            C::CopySize => {
                if !ctx.is_repeat {
                    self.copy_size(); // a held V copies once
                }
            }
            // Taken even when the action is off, so Enter never does something else.
            C::RunEnterAction => {
                let action = OutputAction::parse(&app::settings().enter_action, OutputAction::Copy);
                self.run_output_action(action);
            }
            C::ToggleToolbar => {
                if !ctx.is_repeat {
                    self.toggle_toolbar(); // a held Space must not make it flicker
                }
            }
            _ => return self.run_tool_command(route, &ctx) || self.run_snip_command(command, &ctx),
        }
        true
    }

    /// After anything that may change what the toolbar shows or the IME should do: lay the
    /// toolbar out again, and repaint.
    pub(super) fn refresh(&mut self) {
        let typing = self.editor.text.is_some();
        if typing != self.keys.ime_on && !self.closed {
            self.keys.ime_on = typing;
            crate::win::ime::enable(self.hwnd, typing);
        }
        if self.phase == Phase::Editing && !self.closed {
            self.relayout_toolbar();
        }
        self.invalidate();
    }

    /// Put the IME's composition window at the caret of the text being typed.
    pub(super) fn place_ime_window(&self) {
        if let Some(t) = &self.editor.text {
            let (at, _) = t.caret();
            crate::win::ime::place_composition(self.hwnd, at.x as i32, at.y as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surrogate_pair_makes_one_character() {
        // U+1F600 is D83D DE00 in UTF-16.
        let (pending, c) = combine_utf16(None, 0xD83D);
        assert_eq!((pending, c), (Some(0xD83D), None));
        assert_eq!(combine_utf16(pending, 0xDE00), (None, Some('\u{1F600}')));
    }

    #[test]
    fn plain_and_lone_units() {
        assert_eq!(combine_utf16(None, u16::from(b'a')), (None, Some('a')));
        assert_eq!(combine_utf16(None, 0xDE00), (None, None));
        // A high half followed by a plain character: the half is dropped.
        assert_eq!(
            combine_utf16(Some(0xD83D), u16::from(b'b')),
            (None, Some('b'))
        );
    }
}
