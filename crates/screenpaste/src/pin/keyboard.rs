//! Keyboard handling for a focused pin (C# `PinWindow.Keyboard.cs`). Which command a key
//! runs is decided by the pure [`PinKeyRouter`] from the user's keys ([`ShortcutMap`]); this
//! half builds its context and runs the result, as the menu does for its entries; a modifier
//! tapped on its own goes through [`PinKeyRouter::route_tap`] (Alt: the loupe), and a
//! character no key-down claimed (Shift+= typing +) through [`PinKeyRouter::route_text`].

use screenpaste_core::input::cursor_nudge;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::input::modifier_tap_tracker::ModifierTapTracker;
use screenpaste_core::output::closed_pin_history::PinCloseKind;
use screenpaste_core::output::pin_key_router::{PinCommand, PinKeyContext, PinKeyRouter, PinRoute};
use screenpaste_core::settings::loc;
use screenpaste_core::settings::shortcut_map::ShortcutMap;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

use super::{Pin, manager, tasks};
use crate::app::{self, AppCommand};
use crate::win::{self as platform, clipboard, screen};

/// The zoom step of one wheel notch or one + / - press.
pub(super) const ZOOM_STEP: f64 = 1.1;
/// `cursor_nudge::step` has long since capped by then.
const MAX_NUDGE_REPEAT: i32 = 64;
/// lParam bit 30 of a key message: the key was already down (an auto-repeat).
const PREVIOUS_STATE_BIT: isize = 1 << 30;

#[derive(Debug, Default)]
pub(super) struct KeyState {
    taps: ModifierTapTracker,
    /// Auto-repeats of the held arrow or W/A/S/D key.
    nudge_repeat: i32,
    /// A key held with Alt ran a command since Alt went down.
    alt_chord_ran: bool,
    /// The last key down was an auto-repeat (its typed character too).
    key_repeating: bool,
    /// The last key down ran a command: the characters it types are not keys of their own,
    /// and the Menu key's release opens no second menu.
    down_handled: bool,
}

/// Built per press, so a key changed in the settings applies to open pins at once.
fn user_keys() -> ShortcutMap {
    ShortcutMap::from_settings(&app::settings())
}

fn is_alt_key(key: Key) -> bool {
    matches!(key, Key::LeftAlt | Key::RightAlt)
}

/// A mouse button is held (a drag is in progress): a modifier pressed meanwhile is no tap.
pub(super) fn any_mouse_button_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        // SAFETY: GetKeyState has no preconditions.
        .any(|vk| unsafe { GetKeyState(i32::from(vk.0)) } < 0)
}

impl Pin {
    /// A mouse button, the wheel or losing the focus between a modifier's down and up means
    /// it was part of a gesture (Shift+drag, Ctrl+wheel), not a tap.
    pub(super) fn cancel_taps(&mut self) {
        self.keys.taps.cancel();
    }

    /// WM_KEYDOWN / WM_SYSKEYDOWN; true when a command ran (the key is then kept from
    /// Windows, which would take an Alt chord into menu mode).
    pub(super) fn on_key_down(&mut self, vk: u32, lparam: LPARAM) -> bool {
        let key = Key::from_vk(vk);
        let is_repeat = lparam.0 & PREVIOUS_STATE_BIT != 0;
        let modifiers = platform::modifiers();
        self.keys.key_repeating = is_repeat;
        self.keys.down_handled = false;
        self.keys
            .taps
            .key_down(key, modifiers, any_mouse_button_down());
        if is_alt_key(key) && !is_repeat {
            self.keys.alt_chord_ran = false;
        }

        let ctx = PinKeyContext {
            key,
            modifiers,
            text: platform::key_text(key),
            is_repeat,
            loupe_visible: self.loupe_showing(),
        };
        let keys = user_keys();
        let route = PinKeyRouter::new(&keys).resolve(&ctx);
        if route.command == PinCommand::None {
            return false;
        }
        if modifiers.contains(ModifierKeys::ALT) {
            self.keys.alt_chord_ran = true;
        }
        self.keys.down_handled = true;
        self.run_route(route, ctx);
        true
    }

    /// WM_CHAR / WM_SYSCHAR: a character the key-down left alone (+ typed with Shift+=, an
    /// AltGr symbol). The characters of a key that ran a command are swallowed.
    pub(super) fn on_char(&mut self, code: u32) -> bool {
        if self.keys.down_handled {
            return true;
        }
        let Some(c) = char::from_u32(code).filter(|c| !c.is_control()) else {
            return false; // Ctrl chords type control characters
        };
        let ctx = PinKeyContext {
            modifiers: platform::modifiers(),
            is_repeat: self.keys.key_repeating,
            loupe_visible: self.loupe_showing(),
            ..PinKeyContext::default()
        };
        let keys = user_keys();
        let route = PinKeyRouter::new(&keys).resolve_text(&c.to_string(), &ctx);
        if route.command == PinCommand::None {
            return false;
        }
        self.run_route(route, ctx);
        true
    }

    /// WM_KEYUP / WM_SYSKEYUP. A modifier tapped on its own runs its command (Alt: the loupe;
    /// Shift: its colour format), and the release is kept from Windows, which would take an
    /// Alt tap into menu mode. Windows never saw the handled key of an Alt chord
    /// (Ctrl+Alt+C) either, so it would take that Alt release for a tap too. And the Menu
    /// key opened the menu on its way down, where Windows would open it again on the way up.
    pub(super) fn on_key_up(&mut self, vk: u32) -> bool {
        let key = Key::from_vk(vk);
        let tapped = self.keys.taps.key_up(key);
        if key == Key::Apps && self.keys.down_handled {
            return true;
        }
        if tapped != ModifierKeys::NONE {
            let ctx = PinKeyContext {
                key,
                modifiers: platform::modifiers(),
                loupe_visible: self.loupe_showing(),
                ..PinKeyContext::default()
            };
            let keys = user_keys();
            let command = PinKeyRouter::new(&keys).route_tap(tapped, &ctx);
            if command != PinCommand::None {
                self.keys.alt_chord_ran = false;
                self.run_command(command, &ctx);
                return true;
            }
        }
        if !is_alt_key(key) || !self.keys.alt_chord_ran {
            return false;
        }
        self.keys.alt_chord_ran = false;
        true
    }

    /// Run a routed key: a held key runs it once unless it keeps going (zoom, moves), and a
    /// move or nudge takes its direction from the key its action stands for (its
    /// canonical key), whichever key the user bound to it.
    fn run_route(&mut self, route: PinRoute, pressed: PinKeyContext) {
        if pressed.is_repeat && !route.command.runs_on_repeat() {
            return;
        }
        let ctx = match route.action.and_then(|a| a.canonical) {
            Some(c) => PinKeyContext {
                key: c.key,
                modifiers: c.modifiers,
                ..pressed
            },
            None => pressed,
        };
        self.run_command(route.command, &ctx);
    }

    /// Run a routed command. The menu runs its entries through here as well, with a default
    /// context (no key). Closing, destroying, moves and opacity act on every pin picked with
    /// this one (Ctrl+click, Ctrl+A).
    pub(super) fn run_command(&mut self, command: PinCommand, ctx: &PinKeyContext) {
        let state = self.state;
        match command {
            PinCommand::None => {}
            PinCommand::Close => self.for_group(|p| p.close_as(PinCloseKind::Recoverable)),
            PinCommand::Destroy => self.for_group(|p| p.close_as(PinCloseKind::Destroy)),
            PinCommand::RotateClockwise => self.apply_centered(state.rotate_clockwise()),
            PinCommand::RotateCounterClockwise => {
                self.apply_centered(state.rotate_counter_clockwise())
            }
            PinCommand::FlipHorizontal => self.apply_centered(state.flip_horizontally()),
            PinCommand::FlipVertical => self.apply_centered(state.flip_vertically()),
            PinCommand::ToggleGrayscale => self.apply_centered(state.toggle_grayscale()),
            PinCommand::ToggleInvert => self.apply_centered(state.toggle_invert()),
            PinCommand::ZoomIn => self.apply_centered(state.zoom_by(ZOOM_STEP)),
            PinCommand::ZoomOut => self.apply_centered(state.zoom_by(1.0 / ZOOM_STEP)),
            PinCommand::OpacityUp => {
                self.for_group(|p| p.apply_centered(p.state.with_opacity_step(1)))
            }
            PinCommand::OpacityDown => {
                self.for_group(|p| p.apply_centered(p.state.with_opacity_step(-1)))
            }
            PinCommand::Copy => self.copy_image(),
            PinCommand::CopyAsFile => self.copy_as_file(),
            PinCommand::Save => self.save_as(),
            PinCommand::QuickSave => self.quick_save(),
            PinCommand::Print => self.print(),
            PinCommand::OpenSettings => app::post(AppCommand::OpenSettings),
            PinCommand::Move => self.move_by(ctx.key, ctx.is_repeat),
            PinCommand::NudgeCursor => self.nudge_cursor(ctx.key, ctx.is_repeat),
            PinCommand::OpenMenu => self.open_menu(true),
            PinCommand::PasteClipboard => self.paste_clipboard(),
            PinCommand::CopyText => self.copy_text(),
            PinCommand::SelectAll => manager::select_all_visible(),
            PinCommand::ToggleLoupe => self.set_loupe(!self.loupe.on),
            PinCommand::CopyLoupeColor => self.copy_loupe_colour(),
            PinCommand::CycleLoupeFormat => self.cycle_loupe_format(),
        }
    }

    /// Run `op` on this pin, or, when it is picked, on every shown pin picked with it.
    pub(super) fn for_group(&mut self, mut op: impl FnMut(&mut Pin)) {
        let me = self.key.0;
        for h in manager::group_of(&self.key) {
            if h == me {
                if !self.closed {
                    op(self);
                }
            } else {
                manager::with_pin(h, |p| {
                    if !p.closed {
                        op(p);
                    }
                });
            }
        }
    }

    /// Ctrl+V: show what the clipboard holds instead, keeping the turn, zoom and place (a
    /// text pin is drawn for this pin's monitor).
    fn paste_clipboard(&mut self) {
        match tasks::clipboard_content(self.dpi) {
            Some(content) => self.replace_content(content),
            None => self.warn(loc::t("paste.nothing")),
        }
    }

    /// Ctrl+Shift+C: the text a text or colour pin was made from, as plain text.
    fn copy_text(&self) {
        if let Some(text) = &self.content.source_text {
            clipboard::set_text(Some(app::main_hwnd()), text);
        }
    }

    /// An arrow: move the pin, and every pin picked with it, a pixel, faster while the key
    /// is held. A drag under way owns the position.
    fn move_by(&mut self, key: Key, is_repeat: bool) {
        if self.drag.busy() {
            return;
        }
        let step = cursor_nudge::step(self.next_nudge_repeat(is_repeat));
        let (dx, dy) = cursor_nudge::direction(key);
        self.for_group(|p| p.move_window_by(dx * step, dy * step));
        self.update_loupe(); // another pixel is under the cursor now
    }

    /// W/A/S/D: move the cursor a pixel, faster while the key is held, to pick a colour off
    /// the pin exactly. A drag follows the cursor, so with the left button held they move
    /// the pin a pixel at a time.
    fn nudge_cursor(&mut self, key: Key, is_repeat: bool) {
        let step = cursor_nudge::step(self.next_nudge_repeat(is_repeat));
        let (cx, cy) = screen::cursor_pos();
        let (dx, dy) = cursor_nudge::direction(key);
        let (x, y) = cursor_nudge::clamp(cx + dx * step, cy + dy * step, screen::virtual_screen());
        if (x, y) == (cx, cy) {
            return;
        }
        // SAFETY: moving the cursor has no preconditions.
        if unsafe { SetCursorPos(x, y) }.is_ok() {
            self.follow_cursor();
        }
    }

    fn next_nudge_repeat(&mut self, is_repeat: bool) -> i32 {
        self.keys.nudge_repeat = if is_repeat {
            (self.keys.nudge_repeat + 1).min(MAX_NUDGE_REPEAT)
        } else {
            0
        };
        self.keys.nudge_repeat
    }
}
