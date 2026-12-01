//! The fields that read a key (C# `ShortcutSettingsSection.HotkeyBox` and `KeyCaptureBox`):
//! a read-only edit box, subclassed so that every key pressed in it is taken, Tab, Esc and
//! Delete too, instead of moving the focus or typing.
//!
//! A *gesture* field takes a global hotkey ("Ctrl+F1"); Backspace or Delete empties it. A
//! *shortcut* field takes an in-app key: a chord ("Ctrl+T", "R", "Esc"), the character a
//! symbol key types ("[", "!", with Shift or AltGr as the layout needs), or a modifier tapped
//! on its own ("Shift"). While any field has the keyboard the app lets its global hotkeys go,
//! so pressing one binds it rather than running it. A change is sent to the field's
//! top-level window as [`WM_UI_KEYBOX`](super::WM_UI_KEYBOX).

use std::cell::RefCell;
use std::collections::HashMap;

use screenpaste_core::input::hotkey_gesture;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::input::key_chord::KeyChord;
use screenpaste_core::input::shortcut_key::ShortcutKey;
use screenpaste_core::settings::shortcut_text;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContextEx};
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW, VkKeyScanW};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGC_WANTALLKEYS, DLGC_WANTARROWS, DLGC_WANTCHARS, DLGC_WANTTAB, GA_ROOT, GetAncestor,
    HideCaret, SendMessageW, WM_CHAR, WM_CLEAR, WM_CONTEXTMENU, WM_CUT, WM_DEADCHAR, WM_GETDLGCODE,
    WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NCDESTROY, WM_PASTE,
    WM_RBUTTONDOWN, WM_SETFOCUS, WM_SYSCHAR, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_UNDO,
};

use super::WM_UI_KEYBOX;
use super::controls;
use crate::app::{self, AppCommand};
use crate::win;

/// What a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A global hotkey gesture.
    Gesture,
    /// An in-app key of the capture or a pin.
    Shortcut,
}

struct Field {
    mode: Mode,
    gesture: String,
    shortcut: Option<ShortcutKey>,
    capture: Capture,
}

thread_local! {
    static FIELDS: RefCell<HashMap<isize, Field>> = RefCell::new(HashMap::new());
}

const SUBCLASS_ID: usize = 0x5350_4B42; // "SPKB"

/// Make the key box `hwnd` read keys as `mode`.
pub fn attach(hwnd: HWND, mode: Mode) {
    FIELDS.with(|f| {
        f.borrow_mut().insert(
            hwnd.0 as isize,
            Field {
                mode,
                gesture: String::new(),
                shortcut: None,
                capture: Capture::default(),
            },
        )
    });
    // SAFETY: subclassing our own control; the subclass removes itself on WM_NCDESTROY.
    // An IME would eat the keys, so the field has none.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(field_proc), SUBCLASS_ID, 0);
        let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
    }
}

fn is_field(hwnd: HWND) -> bool {
    FIELDS.with(|f| f.borrow().contains_key(&(hwnd.0 as isize)))
}

/// The gesture a gesture field holds ("" when empty).
pub fn gesture(hwnd: HWND) -> String {
    FIELDS.with(|f| {
        f.borrow()
            .get(&(hwnd.0 as isize))
            .map(|field| field.gesture.clone())
            .unwrap_or_default()
    })
}

/// Show `gesture` in a gesture field (no change is reported).
pub fn set_gesture(hwnd: HWND, gesture: &str) {
    let gesture = gesture.trim().to_owned();
    let shown = gesture_text(&gesture);
    FIELDS.with(|f| {
        if let Some(field) = f.borrow_mut().get_mut(&(hwnd.0 as isize)) {
            field.gesture = gesture;
        }
    });
    controls::set_text(hwnd, &shown);
}

/// The key a shortcut field holds.
pub fn shortcut(hwnd: HWND) -> Option<ShortcutKey> {
    FIELDS.with(|f| {
        f.borrow()
            .get(&(hwnd.0 as isize))
            .and_then(|field| field.shortcut)
    })
}

/// Show `key` in a shortcut field (no change is reported).
pub fn set_shortcut(hwnd: HWND, key: Option<ShortcutKey>) {
    FIELDS.with(|f| {
        if let Some(field) = f.borrow_mut().get_mut(&(hwnd.0 as isize)) {
            field.shortcut = key;
        }
    });
    controls::set_text(hwnd, &key.map(shortcut_text_of).unwrap_or_default());
}

/// A global hotkey as its field shows it ("Shift+[" for "Shift+OemOpenBrackets").
pub fn gesture_text(gesture: &str) -> String {
    shortcut_text::gesture(gesture, &unshifted_text)
}

/// An in-app key as the settings windows show it ("Shift+1" for "!", "Shift (tap)").
pub fn shortcut_text_of(key: ShortcutKey) -> String {
    shortcut_text::key(key, &shifted_key_of, &unshifted_text)
}

/// What `key` types with no modifier held, or `None`: nothing, or a dead key waiting for
/// its letter (C# `KeyboardLayout.UnshiftedText`).
pub fn unshifted_text(key: Key) -> Option<String> {
    let vk = key.to_vk();
    if vk == 0 {
        return None;
    }
    // SAFETY: MapVirtualKeyW has no preconditions.
    let mapped = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) };
    if mapped == 0 || mapped & 0x8000_0000 != 0 {
        return None;
    }
    char::from_u32(mapped & 0xFFFF).map(|c| c.to_string())
}

/// The key that types `c` with Shift alone, as that key types unshifted ("1" for "!" on a
/// US layout); `None` when no key types it, or it takes no modifier or another one.
pub fn shifted_key_of(c: char) -> Option<String> {
    let unit = u16::try_from(u32::from(c)).ok()?;
    // SAFETY: VkKeyScanW has no preconditions.
    let scan = unsafe { VkKeyScanW(unit) };
    if scan == -1 || (scan >> 8) & 0xFF != 1 {
        return None;
    }
    unshifted_text(Key::from_vk((scan & 0xFF) as u32))
}

// ----------------------------------------------------------------- the decisions ---

const COMMAND_MODIFIERS: ModifierKeys = ModifierKeys::CONTROL
    .union(ModifierKeys::ALT)
    .union(ModifierKeys::WINDOWS);

/// A key event in a shortcut field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down {
        key: Key,
        modifiers: ModifierKeys,
        repeat: bool,
    },
    /// The character the last key typed.
    Char(char),
    Up {
        key: Key,
    },
    Mouse,
    FocusLost,
}

/// A shortcut field between key events: a modifier that may be tapped, a symbol key
/// waiting for the character it types.
#[derive(Debug, Default)]
pub struct Capture {
    tap_armed: ModifierKeys,
    pending: Option<(ShortcutKey, Option<String>)>,
}

impl Capture {
    /// The key `event` binds, if any. `unshifted` says what a key types with no modifier.
    pub fn on(
        &mut self,
        event: Event,
        unshifted: &dyn Fn(Key) -> Option<String>,
    ) -> Option<ShortcutKey> {
        match event {
            Event::Down {
                key,
                modifiers,
                repeat,
            } => {
                let modifier = key.modifier_flag();
                if !modifier.is_empty() {
                    if !repeat {
                        self.tap_armed = if modifiers == modifier {
                            modifier
                        } else {
                            ModifierKeys::NONE
                        };
                    }
                    return None;
                }
                self.tap_armed = ModifierKeys::NONE;
                if !KeyChord::is_chord_key(key) {
                    return None;
                }
                let chord = ShortcutKey::chord(key, modifiers);
                let symbol =
                    !modifiers.intersects(COMMAND_MODIFIERS) && is_symbol_key(key, modifiers);
                if symbol || is_alt_gr(modifiers) {
                    // Wait for the character it types: what the layout makes of it (Shift+1
                    // is "!", AltGr+8 is "[" on a German layout).
                    self.pending = Some((chord, unshifted(key)));
                    return None;
                }
                self.pending = None;
                Some(chord)
            }
            Event::Char(c) => {
                let (chord, _) = self.pending.take()?;
                Some(if ShortcutKey::is_character(c) {
                    ShortcutKey::char(c, ModifierKeys::NONE)
                } else {
                    chord
                })
            }
            Event::Up { key } => {
                let modifier = key.modifier_flag();
                if !modifier.is_empty() && modifier == self.tap_armed {
                    self.tap_armed = ModifierKeys::NONE;
                    return Some(ShortcutKey::tap(modifier));
                }
                self.flush()
            }
            Event::Mouse => {
                self.tap_armed = ModifierKeys::NONE;
                None
            }
            Event::FocusLost => {
                // A modifier held while the focus left (Alt+Tab) is no tap when it comes back.
                self.tap_armed = ModifierKeys::NONE;
                self.flush()
            }
        }
    }

    /// A symbol key no character came for (a dead key): its unshifted character, or the
    /// key itself.
    fn flush(&mut self) -> Option<ShortcutKey> {
        let (chord, text) = self.pending.take()?;
        let typed = text
            .as_deref()
            .and_then(single_char)
            .filter(|&c| ShortcutKey::is_character(c));
        Some(match typed {
            Some(c) if chord.modifiers().is_empty() => ShortcutKey::char(c, ModifierKeys::NONE),
            _ => chord,
        })
    }
}

fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// A key bound by the character it types: the punctuation keys, the number pad's operators,
/// and a digit with Shift (on a US layout Shift+1 is "!").
fn is_symbol_key(key: Key, modifiers: ModifierKeys) -> bool {
    KeyChord::is_punctuation_key(key)
        || matches!(key, Key::Add | Key::Subtract | Key::Multiply | Key::Divide)
        || (modifiers == ModifierKeys::SHIFT && key.is_digit())
}

/// AltGr reaches us as Ctrl+Alt (with Shift for its shifted symbols).
fn is_alt_gr(modifiers: ModifierKeys) -> bool {
    ModifierKeys::from_bits(modifiers.bits() & COMMAND_MODIFIERS.bits())
        == ModifierKeys::CONTROL.union(ModifierKeys::ALT)
}

/// What a key pressed in a gesture field does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GestureEdit {
    Keep,
    Clear,
    Set(String),
}

/// A modifier alone or Esc changes nothing, Backspace or Delete empties the field, and a
/// gesture `RegisterHotKey` can take replaces it.
pub fn gesture_edit(key: Key, modifiers: ModifierKeys) -> GestureEdit {
    if key.is_modifier() || matches!(key, Key::System | Key::None | Key::Escape) {
        return GestureEdit::Keep;
    }
    if matches!(key, Key::Back | Key::Delete) {
        return GestureEdit::Clear;
    }
    let candidate = KeyChord::new(key, modifiers).to_string();
    if hotkey_gesture::parse(&candidate).is_some() {
        GestureEdit::Set(candidate)
    } else {
        GestureEdit::Keep
    }
}

// ------------------------------------------------------------------- the window ---

/// The subclass of a key field.
unsafe extern "system" fn field_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let taken = LRESULT(0);
    match msg {
        WM_GETDLGCODE => {
            LRESULT((DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTARROWS | DLGC_WANTTAB) as isize)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let key = Key::from_vk(wparam.0 as u32);
            let repeat = lparam.0 & (1 << 30) != 0;
            on_key_down(hwnd, key, repeat);
            taken
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let key = Key::from_vk(wparam.0 as u32);
            feed(hwnd, Event::Up { key });
            taken
        }
        WM_CHAR | WM_SYSCHAR => {
            if let Some(c) = char::from_u32(wparam.0 as u32) {
                feed(hwnd, Event::Char(c));
            }
            taken
        }
        WM_DEADCHAR | WM_SYSDEADCHAR | WM_CONTEXTMENU | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO => {
            taken
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            feed(hwnd, Event::Mouse);
            // SAFETY: the default handling of our own subclassed control.
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_SETFOCUS => {
            // SAFETY: as above; a read-only field shows no caret.
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // SAFETY: hiding the caret of our own focused control.
            unsafe {
                let _ = HideCaret(Some(hwnd));
            }
            app::post(AppCommand::HoldHotkeys(true));
            result
        }
        WM_KILLFOCUS => {
            feed(hwnd, Event::FocusLost);
            // Moving to another key field keeps the hotkeys let go; anywhere else takes
            // them back.
            if !is_field(HWND(wparam.0 as _)) {
                app::post(AppCommand::HoldHotkeys(false));
            }
            // SAFETY: as above.
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_NCDESTROY => {
            FIELDS.with(|f| f.borrow_mut().remove(&(hwnd.0 as isize)));
            // SAFETY: removing this subclass from the window being destroyed.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(field_proc), SUBCLASS_ID);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
        }
        // SAFETY: as above.
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

fn mode_of(hwnd: HWND) -> Option<Mode> {
    FIELDS.with(|f| f.borrow().get(&(hwnd.0 as isize)).map(|field| field.mode))
}

fn on_key_down(hwnd: HWND, key: Key, repeat: bool) {
    let modifiers = win::modifiers();
    match mode_of(hwnd) {
        Some(Mode::Gesture) => match gesture_edit(key, modifiers) {
            GestureEdit::Keep => {}
            GestureEdit::Clear => changed_gesture(hwnd, ""),
            GestureEdit::Set(g) => changed_gesture(hwnd, &g),
        },
        Some(Mode::Shortcut) => feed(
            hwnd,
            Event::Down {
                key,
                modifiers,
                repeat,
            },
        ),
        None => {}
    }
}

/// Run `event` through a shortcut field; a key it binds is shown and reported.
fn feed(hwnd: HWND, event: Event) {
    let bound = FIELDS.with(|f| {
        let mut fields = f.borrow_mut();
        let field = fields.get_mut(&(hwnd.0 as isize))?;
        if field.mode != Mode::Shortcut {
            return None;
        }
        field.capture.on(event, &unshifted_text)
    });
    if let Some(key) = bound {
        if shortcut(hwnd) != Some(key) {
            set_shortcut(hwnd, Some(key));
            report(hwnd);
        }
    }
}

fn changed_gesture(hwnd: HWND, gesture: &str) {
    if self::gesture(hwnd) != gesture {
        set_gesture(hwnd, gesture);
        report(hwnd);
    }
}

fn report(hwnd: HWND) {
    // SAFETY: telling our own top-level window that its field changed.
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOT);
        SendMessageW(
            root,
            WM_UI_KEYBOX,
            Some(WPARAM(hwnd.0 as usize)),
            Some(LPARAM(0)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A US layout: the "[" key, digits as themselves.
    fn us(key: Key) -> Option<String> {
        match key {
            Key::OemOpenBrackets => Some("[".to_owned()),
            k if k.is_digit() => Some(k.name()[1..].to_owned()),
            _ => None,
        }
    }

    fn down(capture: &mut Capture, key: Key, modifiers: ModifierKeys) -> Option<ShortcutKey> {
        capture.on(
            Event::Down {
                key,
                modifiers,
                repeat: false,
            },
            &us,
        )
    }

    #[test]
    fn a_chord_binds_at_once() {
        let mut c = Capture::default();
        assert_eq!(
            down(&mut c, Key::T, ModifierKeys::CONTROL),
            Some(ShortcutKey::chord(Key::T, ModifierKeys::CONTROL))
        );
        assert_eq!(
            down(&mut c, Key::Escape, ModifierKeys::NONE),
            Some(ShortcutKey::chord(Key::Escape, ModifierKeys::NONE))
        );
    }

    #[test]
    fn shift_digit_binds_the_character_typed() {
        let mut c = Capture::default();
        assert_eq!(down(&mut c, Key::LeftShift, ModifierKeys::SHIFT), None);
        assert_eq!(down(&mut c, Key::D1, ModifierKeys::SHIFT), None);
        assert_eq!(
            c.on(Event::Char('!'), &us),
            Some(ShortcutKey::char('!', ModifierKeys::NONE))
        );
        // Shift's release after another key is no tap.
        assert_eq!(
            c.on(
                Event::Up {
                    key: Key::LeftShift
                },
                &us
            ),
            None
        );
    }

    #[test]
    fn a_dead_symbol_key_falls_back_to_its_unshifted_character() {
        let mut c = Capture::default();
        assert_eq!(down(&mut c, Key::OemOpenBrackets, ModifierKeys::NONE), None);
        assert_eq!(
            c.on(
                Event::Up {
                    key: Key::OemOpenBrackets
                },
                &us
            ),
            Some(ShortcutKey::char('[', ModifierKeys::NONE))
        );
    }

    #[test]
    fn alt_gr_without_a_character_stays_a_chord() {
        let mut c = Capture::default();
        let alt_gr = ModifierKeys::CONTROL.union(ModifierKeys::ALT);
        assert_eq!(down(&mut c, Key::E, alt_gr), None);
        assert_eq!(
            c.on(Event::FocusLost, &us),
            Some(ShortcutKey::chord(Key::E, alt_gr))
        );
    }

    #[test]
    fn a_modifier_alone_is_a_tap() {
        let mut c = Capture::default();
        assert_eq!(down(&mut c, Key::LeftCtrl, ModifierKeys::CONTROL), None);
        assert_eq!(
            c.on(Event::Up { key: Key::LeftCtrl }, &us),
            Some(ShortcutKey::tap(ModifierKeys::CONTROL))
        );
    }

    #[test]
    fn leaving_the_field_disarms_the_tap() {
        let mut c = Capture::default();
        down(&mut c, Key::LeftAlt, ModifierKeys::ALT);
        assert_eq!(c.on(Event::FocusLost, &us), None);
        assert_eq!(c.on(Event::Up { key: Key::LeftAlt }, &us), None);
    }

    #[test]
    fn a_click_disarms_the_tap() {
        let mut c = Capture::default();
        down(&mut c, Key::LeftShift, ModifierKeys::SHIFT);
        c.on(Event::Mouse, &us);
        assert_eq!(
            c.on(
                Event::Up {
                    key: Key::LeftShift
                },
                &us
            ),
            None
        );
    }

    #[test]
    fn gesture_fields_take_registrable_gestures() {
        assert_eq!(
            gesture_edit(Key::F1, ModifierKeys::CONTROL),
            GestureEdit::Set("Ctrl+F1".to_owned())
        );
        assert_eq!(
            gesture_edit(Key::A, ModifierKeys::SHIFT.union(ModifierKeys::CONTROL)),
            GestureEdit::Set("Ctrl+Shift+A".to_owned())
        );
        // A bare letter needs Ctrl, Alt or Win.
        assert_eq!(gesture_edit(Key::A, ModifierKeys::NONE), GestureEdit::Keep);
        assert_eq!(
            gesture_edit(Key::Escape, ModifierKeys::NONE),
            GestureEdit::Keep
        );
        assert_eq!(
            gesture_edit(Key::LeftCtrl, ModifierKeys::CONTROL),
            GestureEdit::Keep
        );
        assert_eq!(
            gesture_edit(Key::Delete, ModifierKeys::NONE),
            GestureEdit::Clear
        );
    }
}
