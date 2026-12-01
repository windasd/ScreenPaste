//! Every open pin (C# `PinManager.cs`): the registry, the pins closed recoverably, the
//! multi-selection, hiding and click-through for the global hotkeys, and the global-Esc
//! policy:
//!   • a focused pin closes itself (its own key handler);
//!   • Esc when NO pin is focused closes every shown pin at once (unless
//!     `pin_global_esc_closes_all` is off); hidden pins are left alone.
//!
//! The second case needs a low-level keyboard hook, installed only while pins exist.
//!
//! Snipaste's close-versus-destroy model: a pin closed any way but Destroy goes to the
//! closed history, and the paste hotkey opens the newest one again where it was. Ctrl+click
//! on a pin picks it, Ctrl+A picks every shown one; a move, a fade, a reset, a close or a
//! destroy on a picked pin then acts on all of them ([`group_of`]). A plain click on a pin
//! not picked, hiding the pins, or the app losing the focus ends the selection.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::output::closed_pin_history::{
    ClosedPinHistory, PinCloseKind, closed_pin_capacity,
};
use screenpaste_core::output::pin_content::ClosedPin;
use screenpaste_core::output::pin_hit_test;
use screenpaste_core::output::pin_selection::PinSelection;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, HHOOK, IsWindowVisible, KBDLLHOOKSTRUCT, PostMessageW,
    SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SetForegroundWindow, SetWindowsHookExW, ShowWindow,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use super::tasks::PinTask;
use super::{Pin, PinKey, WM_PIN_REFRESH};
use crate::app::{self, AppCommand};
use crate::win::{clipboard, screen, window};

struct Entry {
    hwnd: isize,
    key: Arc<PinKey>,
    pin: Rc<RefCell<Pin>>,
}

thread_local! {
    /// Every open pin, oldest first.
    static PINS: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    /// Pins put away by [`toggle_all_visible`] (hidden, not closed).
    static HIDDEN: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    static SELECTION: RefCell<PinSelection<PinKey>> = RefCell::new(PinSelection::empty());
    /// Sized on each close, from the settings of the moment.
    static CLOSED: RefCell<ClosedPinHistory<ClosedPin>> = RefCell::new(ClosedPinHistory::new(0));
    /// The clipboard's sequence number when a pin was last closed recoverably: while the
    /// clipboard stays so, the paste hotkey brings the pin back (`paste_decision`).
    static SEQUENCE_AT_LAST_CLOSE: Cell<Option<u32>> = const { Cell::new(None) };
    /// Set while the capture overlay is up, so Esc there won't wipe existing pins.
    static CAPTURE_ACTIVE: Cell<bool> = const { Cell::new(false) };
    /// Pins' own dialogs open (save, print, a message, the menu).
    static DIALOG_DEPTH: Cell<u32> = const { Cell::new(0) };
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
}

fn hwnd_of(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

fn raw(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn is_window_visible(raw: isize) -> bool {
    // SAFETY: IsWindowVisible only reads the window's state (false for a stale handle).
    unsafe { IsWindowVisible(hwnd_of(raw)).as_bool() }
}

// ------------------------------------------------------------------ registry ---

/// A new pin's window exists: keep it, and listen for the global Esc while pins exist.
pub(super) fn register(hwnd: HWND, key: Arc<PinKey>, pin: Rc<RefCell<Pin>>) {
    PINS.with(|p| {
        p.borrow_mut().push(Entry {
            hwnd: raw(hwnd),
            key,
            pin,
        })
    });
    // Installed afresh for every new pin: Windows silently drops a low-level hook whose
    // thread was once too slow to answer (a large save), and nothing would tell us.
    uninstall_hook();
    install_hook();
}

/// A pin is going: forget it (the selection and the hidden pins too).
pub(super) fn unregister(hwnd: HWND) {
    let gone = raw(hwnd);
    let removed: Vec<Entry> = PINS.with(|p| {
        let mut pins = p.borrow_mut();
        let (gone_entries, kept) = std::mem::take(&mut *pins)
            .into_iter()
            .partition(|e| e.hwnd == gone);
        *pins = kept;
        gone_entries
    });
    HIDDEN.with(|h| h.borrow_mut().remove(&gone));
    if let Some(key) = removed.first().map(|e| Arc::clone(&e.key)) {
        let next = SELECTION.with(|s| s.borrow().without(&key));
        set_selection(next);
    }
    // The entries (and their handles on the pin) go outside the registry's borrow.
    drop(removed);
    if PINS.with(|p| p.borrow().is_empty()) {
        uninstall_hook();
    }
}

/// Run `f` on the pin of window `hwnd`; `None` when there is no such pin or its handler is
/// busy (it is the one asking).
pub(super) fn with_pin<R>(hwnd: isize, f: impl FnOnce(&mut Pin) -> R) -> Option<R> {
    let pin = PINS.with(|p| {
        p.borrow()
            .iter()
            .find(|e| e.hwnd == hwnd)
            .map(|e| Rc::clone(&e.pin))
    })?;
    let mut guard = pin.try_borrow_mut().ok()?;
    Some(f(&mut guard))
}

/// The open pins' windows, oldest first.
pub(super) fn handles() -> Vec<isize> {
    PINS.with(|p| p.borrow().iter().map(|e| e.hwnd).collect())
}

/// The pins on screen now.
pub(super) fn visible_handles() -> Vec<isize> {
    handles()
        .into_iter()
        .filter(|&h| is_window_visible(h))
        .collect()
}

/// The open pins, topmost first (EnumWindows walks the top-level windows in Z order).
fn pins_in_z_order() -> Vec<isize> {
    let pins: HashSet<isize> = handles().into_iter().collect();
    screen::enumerate_top_level()
        .into_iter()
        .map(raw)
        .filter(|h| pins.contains(h))
        .collect()
}

/// Where pin `hwnd` is on screen, frame included; empty when it is not there.
pub(super) fn screen_rect_of(hwnd: isize) -> Rect {
    with_pin(hwnd, |p| p.screen_rect()).unwrap_or(Rect::EMPTY)
}

/// Show a new pin, taking the focus or leaving it where it is.
pub(super) fn show_new(hwnd: HWND, activate: bool) {
    // SAFETY: showing our own window; SetForegroundWindow fails harmlessly when Windows
    // does not let us take the foreground.
    unsafe {
        if !activate {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Ask pin `hwnd` to draw itself again once its handler is free.
fn request_refresh(hwnd: isize) {
    // SAFETY: posting to one of our windows; a stale handle fails harmlessly.
    unsafe {
        let _ = PostMessageW(Some(hwnd_of(hwnd)), WM_PIN_REFRESH, WPARAM(0), LPARAM(0));
    }
}

// ----------------------------------------------------------------- selection ---

pub(super) fn is_selected(key: &Arc<PinKey>) -> bool {
    SELECTION.with(|s| s.try_borrow().is_ok_and(|s| s.contains(key)))
}

/// Ctrl+click on a pin: pick it, or drop it from the selection.
pub(super) fn toggle_selected(key: &Arc<PinKey>) {
    let next = SELECTION.with(|s| s.borrow().toggle(key));
    set_selection(next);
}

/// Ctrl+A on a pin: pick every shown pin as well.
pub(super) fn select_all_visible() {
    let shown: HashSet<isize> = visible_handles().into_iter().collect();
    let keys: Vec<Arc<PinKey>> = PINS.with(|p| {
        p.borrow()
            .iter()
            .filter(|e| shown.contains(&e.hwnd))
            .map(|e| Arc::clone(&e.key))
            .collect()
    });
    let next = SELECTION.with(|s| s.borrow().with(keys.iter()));
    set_selection(next);
}

/// A plain click on a pin not picked, hiding the pins, or the app losing the focus.
pub(crate) fn clear_selection() {
    if SELECTION.with(|s| s.borrow().is_empty()) {
        return;
    }
    set_selection(PinSelection::empty());
}

/// What a move, a fade, a reset, a close or a destroy on the pin `key` acts on: every
/// shown pin picked with it when it is picked, else just itself.
pub(super) fn group_of(key: &Arc<PinKey>) -> Vec<isize> {
    let group = SELECTION.with(|s| s.borrow().group_for(key));
    group
        .iter()
        .map(|k| k.0)
        .filter(|&h| h == key.0 || is_window_visible(h))
        .collect()
}

/// Take `next`; the pins it picks or drops redraw their frames.
fn set_selection(next: PinSelection<PinKey>) {
    let touched: Vec<isize> = SELECTION.with(|s| {
        let current = s.borrow();
        let same = current.len() == next.len()
            && current
                .items()
                .iter()
                .zip(next.items())
                .all(|(a, b)| Arc::ptr_eq(a, b));
        if same {
            return Vec::new();
        }
        let mut touched: Vec<isize> = current
            .items()
            .iter()
            .chain(next.items())
            .map(|k| k.0)
            .collect();
        touched.sort_unstable();
        touched.dedup();
        touched
    });
    if touched.is_empty() {
        return;
    }
    SELECTION.with(|s| *s.borrow_mut() = next);
    for h in touched {
        request_refresh(h);
    }
}

// -------------------------------------------------------------- closed pins ---

/// A pin is closing (it calls this while its window still exists): keep it unless it is
/// being destroyed, within the capacity its settings give now.
pub(super) fn remember(closed: ClosedPin, kind: PinCloseKind) {
    let capacity = closed_pin_capacity(closed.settings.max_recoverable_closed_pins);
    CLOSED.with(|c| {
        let mut history = c.borrow_mut();
        history.set_capacity(capacity);
        history.add(closed, kind);
    });
    if kind == PinCloseKind::Recoverable {
        SEQUENCE_AT_LAST_CLOSE.set(Some(clipboard::sequence_number()));
    }
}

/// How many closed pins can still be brought back.
pub(super) fn closed_count() -> usize {
    CLOSED.with(|c| c.borrow().len())
}

pub(super) fn sequence_at_last_close() -> Option<u32> {
    SEQUENCE_AT_LAST_CLOSE.get()
}

/// Open the newest closed pin again, as and where it was. False when none is left.
pub(super) fn restore_last_closed() -> bool {
    let Some(closed) = CLOSED.with(|c| c.borrow_mut().pop()) else {
        return false;
    };
    super::open_content(closed.content, closed.left, closed.top, closed.state);
    true
}

// ------------------------------------------------------------- global hotkeys ---

/// Shift+F3: hide every shown pin, or, with none shown, show the ones hidden this way again
/// where they were. A hidden pin is not closed, and the global Esc leaves it be.
pub fn toggle_all_visible() {
    let shown = visible_handles();
    if !shown.is_empty() {
        clear_selection();
        for h in shown {
            HIDDEN.with(|hidden| hidden.borrow_mut().insert(h));
            // SAFETY: hiding our own window.
            unsafe {
                let _ = ShowWindow(hwnd_of(h), SW_HIDE);
            }
        }
        return;
    }
    let hidden: Vec<isize> = HIDDEN.with(|h| h.borrow_mut().drain().collect());
    for h in hidden {
        // SAFETY: showing our own window again, without stealing the focus.
        unsafe {
            let _ = ShowWindow(hwnd_of(h), SW_SHOWNOACTIVATE);
        }
    }
}

/// The click-through hotkey: the shown pin under (`x`, `y`) (physical screen px; the
/// topmost, should several overlap) lets clicks through to the window beneath, or takes
/// them again. With no pin there, every pin takes clicks again, so a pin made
/// click-through can always be got back.
pub fn toggle_click_through_at(x: i32, y: i32) {
    let shown: Vec<isize> = pins_in_z_order()
        .into_iter()
        .filter(|&h| is_window_visible(h))
        .collect();
    let rects: Vec<Rect> = shown.iter().map(|&h| screen_rect_of(h)).collect();
    match pin_hit_test::find(&rects, Point::new(f64::from(x), f64::from(y))) {
        Some(i) => {
            with_pin(shown[i], |p| p.set_click_through(!p.click_through));
        }
        None => make_all_clickable(),
    }
}

/// The tray's escape hatch: every pin takes clicks again.
pub fn make_all_clickable() {
    for h in handles() {
        with_pin(h, |p| p.set_click_through(false));
    }
}

/// The app says whether its capture overlay is up.
pub fn set_capture_active(active: bool) {
    CAPTURE_ACTIVE.set(active);
}

pub(super) fn capture_active() -> bool {
    CAPTURE_ACTIVE.get()
}

/// Held while a pin's modal dialog is up: Esc then only cancels the dialog, as no pin is
/// focused meanwhile, which would otherwise read as "close every pin".
pub(super) struct DialogGuard(());

pub(super) fn showing_dialog() -> DialogGuard {
    DIALOG_DEPTH.set(DIALOG_DEPTH.get() + 1);
    DialogGuard(())
}

impl Drop for DialogGuard {
    fn drop(&mut self) {
        DIALOG_DEPTH.set(DIALOG_DEPTH.get().saturating_sub(1));
    }
}

fn dialog_showing() -> bool {
    DIALOG_DEPTH.get() > 0
}

// --------------------------------------------------------------- global Esc ---

fn install_hook() {
    // SAFETY: a low-level keyboard hook for this thread's message loop; the callback only
    // reads the event and posts work.
    let hook = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(keyboard_hook),
            Some(window::instance()),
            0,
        )
    };
    match hook {
        Ok(h) => HOOK.set(Some(h)),
        Err(e) => app::log_error(&format!("installing the pins' Esc hook failed: {e}")),
    }
}

fn uninstall_hook() {
    if let Some(h) = HOOK.take() {
        // SAFETY: unhooking the hook installed above, once.
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let message = wparam.0 as u32;
    if code >= 0 && (message == WM_KEYDOWN || message == WM_SYSKEYDOWN) && lparam.0 != 0 {
        // SAFETY: for WH_KEYBOARD_LL, lParam points to a KBDLLHOOKSTRUCT for this call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.vkCode == u32::from(VK_ESCAPE.0) {
            // A panic must not unwind out of the hook (that aborts the app): it is dropped.
            let _ = std::panic::catch_unwind(on_global_escape);
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Esc anywhere. Not while a capture or a pin's dialog is up, and not while a pin has the
/// focus (its own Esc closes just that one); otherwise every shown pin closes, recoverably,
/// once the hook has returned.
fn on_global_escape() {
    if CAPTURE_ACTIVE.get() || dialog_showing() {
        return;
    }
    // SAFETY: GetForegroundWindow has no preconditions.
    let foreground = raw(unsafe { GetForegroundWindow() });
    let pin_focused = PINS.with(|p| {
        p.try_borrow()
            .map_or(true, |pins| pins.iter().any(|e| e.hwnd == foreground))
    });
    if !pin_focused {
        app::post(AppCommand::PinTask(PinTask::CloseAllShown));
    }
}

/// The global Esc's work: close every shown pin, recoverably. Hidden pins are put away,
/// not in the way, so they stay.
pub(super) fn close_all_shown() {
    if CAPTURE_ACTIVE.get() || dialog_showing() || !app::settings().pin_global_esc_closes_all {
        return;
    }
    for h in visible_handles() {
        with_pin(h, |p| p.close_as(PinCloseKind::Recoverable));
    }
}
