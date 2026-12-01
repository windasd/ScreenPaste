//! The pins' work that runs from the app's command handling: anything modal (the menu, the
//! save and print dialogs, message boxes), the global Esc, and the paste hotkey (C#
//! `App.Pins.cs`): paste pins what the clipboard holds near the cursor, or, with the
//! clipboard unchanged since the last paste or the last close, brings back the pin closed
//! last (`paste_decision`).

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use screenpaste_core::editor::color_text;
use screenpaste_core::geom::Point;
use screenpaste_core::output::clipboard_pin_source::ClipboardPin;
use screenpaste_core::output::paste_decision::{self, PasteChoice};
use screenpaste_core::output::pin_content::PinContent;
use screenpaste_core::output::pin_geometry;
use screenpaste_core::output::pin_transform_state::PinTransformState;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, IsWindowVisible, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    MESSAGEBOX_STYLE, MessageBoxW, SW_HIDE, SW_SHOW, ShowWindow,
};
use windows::core::HSTRING;

use super::layout::round_px;
use super::{manager, menu, outputs, text_render};
use crate::app::{self, AppCommand};
use crate::win::print::{self, Printed};
use crate::win::tray::BalloonIcon;
use crate::win::{clipboard, save_dialog, screen};

/// Work a pin hands to the app, by its window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinTask {
    /// The right-click menu; `keyboard`: opened by a key, so maybe over the pin's middle.
    Menu {
        pin: isize,
        keyboard: bool,
    },
    SaveAs {
        pin: isize,
    },
    Print {
        pin: isize,
    },
    /// A warning about the pin, in a message box.
    Warn {
        pin: isize,
        text: String,
    },
    /// The first double-click's tip: close this pin?
    AskDoubleClickClose {
        pin: isize,
    },
    /// The global Esc: close every shown pin.
    CloseAllShown,
}

thread_local! {
    /// The clipboard's sequence number at the last paste.
    static PASTE_SEQUENCE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Run a pin's task (from the app's command handling, where modal loops are safe).
pub fn run_task(task: PinTask) {
    match task {
        PinTask::Menu { pin, keyboard } => menu::show(pin, keyboard),
        PinTask::SaveAs { pin } => save_as(pin),
        PinTask::Print { pin } => print_pin(pin),
        PinTask::Warn { pin, text } => warn(pin, &text),
        PinTask::AskDoubleClickClose { pin } => ask_double_click_close(pin),
        PinTask::CloseAllShown => manager::close_all_shown(),
    }
}

fn hwnd_of(pin: isize) -> HWND {
    HWND(pin as *mut _)
}

/// A modal message box over pin `pin` (or the app, when the pin is gone).
fn message_box(pin: isize, text: &str, caption: &str, style: MESSAGEBOX_STYLE) -> bool {
    let owner = if manager::handles().contains(&pin) {
        hwnd_of(pin)
    } else {
        app::main_hwnd()
    };
    let _dialog = manager::showing_dialog();
    // SAFETY: a modal message box with valid strings, owned by one of our windows.
    let answer = unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            &HSTRING::from(caption),
            style | MB_SETFOREGROUND,
        )
    };
    answer == IDYES
}

fn warn(pin: isize, text: &str) {
    message_box(pin, text, "ScreenPaste", MB_OK | MB_ICONWARNING);
}

/// The one-time tip: a double-click closes the pin, it can be brought back, and the menu
/// turns this off. Asked once whatever the answer.
fn ask_double_click_close(pin: isize) {
    if manager::with_pin(pin, |p| p.asking_double_click = false).is_none() {
        return; // closed meanwhile
    }
    let yes = message_box(
        pin,
        &loc::t("pin.dblClickMsg"),
        &loc::t("pin.dblClickTitle"),
        MB_YESNO | MB_ICONQUESTION,
    );
    app::update_settings(|s| s.pin_double_click_tip_shown = true);
    if yes {
        menu::close_group(pin);
    }
}

/// Ctrl+S: prompt for a path and save as PNG or JPEG.
fn save_as(pin: isize) {
    let Some(image) = manager::with_pin(pin, |p| p.rendered_image()) else {
        return;
    };
    let dir = PathBuf::from(app::settings().save_directory);
    let chosen = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            let _dialog = manager::showing_dialog();
            save_dialog::ask_save_path(hwnd_of(pin), &dir, &outputs::suggested_name())
                .map_err(|e| e.message())
        });
    let saved = match chosen {
        Ok(Some(path)) => outputs::save_image(&image, &path),
        Ok(None) => Ok(()), // cancelled
        Err(e) => Err(e),
    };
    if let Err(e) = saved {
        warn(pin, &loc::tf("pin.saveFailed", &[&e]));
    }
}

/// Ctrl+P: print on one page. Once a printer is chosen the pin steps aside, so a printer's
/// own dialog (a PDF printer asking for a file name) cannot open behind this topmost
/// window, and it comes back afterwards however the job went.
fn print_pin(pin: isize) {
    let Some(image) = manager::with_pin(pin, |p| p.rendered_image()) else {
        return;
    };
    let hwnd = hwnd_of(pin);
    let result = {
        let _dialog = manager::showing_dialog();
        print::print_image(hwnd, &image, &loc::t("app.name"), || {
            // SAFETY: hiding our own window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        })
    };
    // SAFETY: showing our own window again if it is still open and was put aside.
    unsafe {
        if manager::handles().contains(&pin) && !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
    match result {
        Ok(Printed::Yes | Printed::Cancelled) => {}
        Err(e) => warn(pin, &loc::tf("print.failed", &[&e])),
    }
}

/// What the clipboard holds as a pin's content drawn for a monitor of `scale` (physical px
/// per DIP), or `None`: nothing a pin can show, or the clipboard stayed locked. Text and
/// colour values are drawn as pins that keep their text.
pub(super) fn clipboard_content(scale: f64) -> Option<PinContent> {
    match clipboard::read_pin(color_text::parse)? {
        ClipboardPin::Image(image) => Some(PinContent::new(image)),
        ClipboardPin::Color { color, text } => {
            let image = text_render::render_color(color, scale)?;
            Some(PinContent::with_text(Arc::new(image), text))
        }
        ClipboardPin::Text(text) => {
            let image = text_render::render_text(&text, scale)?;
            Some(PinContent::with_text(Arc::new(image), text))
        }
    }
}

/// F3 and the tray's Paste: restore the pin closed last while the clipboard is as it was,
/// else pin the clipboard.
pub fn paste_or_restore() {
    let sequence = clipboard::sequence_number();
    let choice = paste_decision::decide(
        sequence,
        PASTE_SEQUENCE.get(),
        manager::sequence_at_last_close(),
        manager::closed_count(),
    );
    if choice == PasteChoice::Restore && manager::restore_last_closed() {
        return;
    }
    paste_clipboard(sequence);
}

/// A pin of the clipboard with its top-left at the cursor, kept on that monitor's work
/// area. A text pin is drawn at that monitor's scale.
fn paste_clipboard(sequence: u32) {
    PASTE_SEQUENCE.set(Some(sequence));
    let (x, y) = screen::cursor_pos();
    let monitor = screen::monitor_at(x, y);
    let Some(content) = clipboard_content(monitor.scale) else {
        app::post(AppCommand::Balloon {
            text: loc::t("paste.nothing"),
            icon: BalloonIcon::Info,
        });
        return;
    };
    let at = pin_geometry::paste_at(
        Point::new(f64::from(x), f64::from(y)),
        content.image.width() as i32,
        content.image.height() as i32,
        monitor.work.to_rect(),
    );
    super::open_content(
        content,
        round_px(at.x),
        round_px(at.y),
        PinTransformState::IDENTITY,
    );
}
