//! ScreenPaste for Windows: a screenshot, annotation and pin tool (Rust port of the C# app).
//!
//! The binary runs one UI thread: it takes the single-instance lock, initialises COM, then
//! the app creates its hidden main window and tray icon and the message loop runs until the
//! user exits from the tray.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod pin;
#[cfg(windows)]
mod recording;
mod ui;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    use screenpaste_core::settings::loc;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, TranslateMessage,
    };

    win::set_dpi_awareness();
    loc::init(None, &win::ui_culture());

    // The C# app's mutex name in release builds (one ScreenPaste at a time, whichever it is);
    // a separate one in debug builds so a dev build runs beside the installed app.
    let mutex = if cfg!(debug_assertions) {
        "ScreenPaste_Dev_SingleInstance_Mutex"
    } else {
        "ScreenPaste_SingleInstance_Mutex"
    };
    let Some(_instance_lock) = win::single_instance(mutex) else {
        win::message_box(None, &loc::t("msg.running"), false);
        return;
    };

    // SAFETY: initialising COM for this (UI) thread before any COM object is created.
    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
        return;
    }

    if let Err(e) = app::start() {
        win::message_box(None, &e.message(), true);
        return;
    }

    let mut msg = MSG::default();
    // SAFETY: the standard message loop on the thread that owns every window.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab, Enter and Esc in the settings windows and dialogs are theirs.
            if !ui::translate_dialog_message(&msg) {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Commands posted by the windows run here, outside every window handler.
            app::drain();
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "ScreenPaste runs on Windows only; the platform-independent core is screenpaste-core."
    );
}
