//! The global hotkeys (C# `App.Hotkeys.cs`, over the ported `GlobalHotkeyTable`): registered
//! one by one, so one another app holds leaves the rest working and is reported; and what
//! each does: the snip modes, the custom and delayed snips, clearing the snip history.

use std::collections::HashMap;

use screenpaste_core::geom::PixelRect;
use screenpaste_core::settings::global_hotkey_table::{
    self, GlobalHotkeyAction, GlobalHotkeyBinding,
};
use screenpaste_core::settings::loc;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, AppCommand, CaptureMode, post, settings, update_settings};
use crate::win::tray::BalloonIcon;
use crate::win::{hotkey, screen, tray};

/// A delayed start waits at least this long, so a dialog that asked for it is off screen.
const MIN_SNIP_DELAY_MS: u32 = 250;
/// The longest delay the custom snip allows.
const MAX_SNIP_DELAY_SECONDS: f64 = 60.0;
/// The timer id of the pending delayed snip.
pub(super) const SNIP_TIMER: usize = 1;

/// What a delayed snip starts when its timer fires.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingSnip {
    pub mode: CaptureMode,
    pub preset: Option<PixelRect>,
}

/// Global hotkey state kept by the app.
#[derive(Debug, Default)]
pub(super) struct HotkeyState {
    /// id -> gesture last registered (or tried), so only a changed failure is reported again.
    attempted: HashMap<i32, String>,
    /// The settings window is reading keys: every hotkey is let go meanwhile.
    held: bool,
    pub pending: Option<PendingSnip>,
}

impl App {
    /// (Re)register every assigned global hotkey from the settings. All are let go first,
    /// so two hotkeys can swap gestures. A failure is reported once: at startup
    /// (`warn_all`), or later when its gesture was just changed.
    pub(super) fn register_hotkeys(&mut self, warn_all: bool) {
        if self.hotkeys.held {
            return;
        }
        for h in global_hotkey_table::all() {
            hotkey::unregister(self.hwnd, h.id);
        }
        let mut attempted = HashMap::new();
        let mut failed = Vec::new();
        for binding in global_hotkey_table::bindings(&settings()) {
            let id = binding.hotkey.id;
            let ok = binding
                .win32
                .is_some_and(|w| hotkey::register(self.hwnd, id, w.modifiers, w.virtual_key));
            let changed = self.hotkeys.attempted.get(&id) != Some(&binding.gesture);
            attempted.insert(id, binding.gesture.clone());
            if !ok && (warn_all || changed) {
                failed.push(binding);
            }
        }
        self.hotkeys.attempted = attempted;
        self.warn_hotkeys_failed(&failed);
    }

    fn warn_hotkeys_failed(&self, failed: &[GlobalHotkeyBinding]) {
        let text = match failed {
            [] => return,
            // The capture hotkey alone keeps its own message: it says the tray still captures.
            [only] if only.hotkey.action == GlobalHotkeyAction::Capture => {
                loc::tf("msg.hotkeyFail", &[&only.gesture])
            }
            _ => {
                let list: Vec<String> = failed
                    .iter()
                    .map(|f| format!("{} ({})", loc::t(f.hotkey.label_key), f.gesture))
                    .collect();
                loc::tf("msg.hotkeysFail", &[&list.join(", ")])
            }
        };
        tray::balloon(self.hwnd, "ScreenPaste", &text, BalloonIcon::Warning);
    }

    /// While a hotkey field of the settings window has the keyboard, the global hotkeys are
    /// let go, so pressing F3 there types F3 rather than pasting.
    pub(super) fn hold_hotkeys(&mut self, hold: bool) {
        if hold == self.hotkeys.held {
            return;
        }
        if hold {
            for h in global_hotkey_table::all() {
                hotkey::unregister(self.hwnd, h.id);
            }
            self.hotkeys.held = true;
        } else {
            self.hotkeys.held = false;
            self.register_hotkeys(false);
        }
    }

    /// The tray's switch for the capture hotkey: off lets F1 go (a game wants it) without
    /// forgetting the gesture; on takes it back.
    pub(super) fn toggle_capture_hotkey(&mut self) {
        update_settings(|s| s.capture_hotkey_enabled = !s.capture_hotkey_enabled);
        self.register_hotkeys(false); // switched back on but taken meanwhile: says so
        tray::set_tip(self.hwnd, &self.tray_tip());
    }

    pub(super) fn on_hotkey(&mut self, id: i32) {
        let Some(h) = global_hotkey_table::by_id(id) else {
            return;
        };
        let snip = |mode| post(AppCommand::SnipMode(mode));
        match h.action {
            GlobalHotkeyAction::Capture => post(AppCommand::StartCapture {
                mode: CaptureMode::Normal,
                preset: None,
            }),
            GlobalHotkeyAction::Record => post(AppCommand::ToggleRecord),
            GlobalHotkeyAction::SnipAndCopy => snip(CaptureMode::Copy),
            GlobalHotkeyAction::CustomSnip => post(AppCommand::OpenCustomSnip),
            GlobalHotkeyAction::Paste => post(AppCommand::PasteOrRestore),
            GlobalHotkeyAction::HidePins => post(AppCommand::TogglePinsVisible),
            GlobalHotkeyAction::ClickThrough => post(AppCommand::ToggleClickThroughAtCursor),
            GlobalHotkeyAction::SnipAndPin => snip(CaptureMode::Pin),
            GlobalHotkeyAction::SnipCopyAndPin => snip(CaptureMode::CopyAndPin),
            GlobalHotkeyAction::LastAreaCopy => snip(CaptureMode::LastAreaCopy),
            GlobalHotkeyAction::FullScreenCopy => snip(CaptureMode::FullScreenCopy),
            GlobalHotkeyAction::ActiveWindow => snip(CaptureMode::ActiveWindow),
            GlobalHotkeyAction::ActiveScreen => snip(CaptureMode::ActiveScreen),
            GlobalHotkeyAction::DelayedSnip => {
                let seconds = settings().snip_delay_seconds;
                self.start_after_delay(
                    seconds,
                    PendingSnip {
                        mode: CaptureMode::Normal,
                        preset: None,
                    },
                );
            }
            GlobalHotkeyAction::ClearSnipHistory => post(AppCommand::ClearSnipHistory),
        }
    }

    /// A capture in `mode` with the area the mode chooses up front (read now, before the
    /// overlay covers the screen). The last area with none yet, or an active window that
    /// cannot be read, leaves the area to frame by hand.
    pub(super) fn start_snip_mode(&mut self, mode: CaptureMode) {
        let preset = match mode {
            CaptureMode::LastAreaCopy => self.last_area,
            CaptureMode::FullScreenCopy => Some(screen::virtual_screen()),
            CaptureMode::ActiveWindow => screen::foreground_window_bounds(),
            CaptureMode::ActiveScreen => {
                let (x, y) = screen::cursor_pos();
                Some(screen::monitor_at(x, y).bounds)
            }
            CaptureMode::Normal
            | CaptureMode::Copy
            | CaptureMode::Pin
            | CaptureMode::CopyAndPin => None,
        };
        self.start_capture(mode, preset);
    }

    /// Start `snip` after `seconds` (0–60). A new delayed start replaces one still waiting.
    pub(super) fn start_after_delay(&mut self, seconds: f64, snip: PendingSnip) {
        let ms = (seconds.clamp(0.0, MAX_SNIP_DELAY_SECONDS) * 1000.0) as u32;
        self.hotkeys.pending = Some(snip);
        // SAFETY: a timer on our own window; SetTimer with the same id replaces the old one.
        unsafe {
            SetTimer(Some(self.hwnd), SNIP_TIMER, ms.max(MIN_SNIP_DELAY_MS), None);
        }
    }

    pub(super) fn on_timer(&mut self, id: usize) {
        if id != SNIP_TIMER {
            return;
        }
        // SAFETY: stopping our own one-shot timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SNIP_TIMER);
        }
        if let Some(snip) = self.hotkeys.pending.take() {
            self.start_capture(snip.mode, snip.preset);
        }
    }
}
