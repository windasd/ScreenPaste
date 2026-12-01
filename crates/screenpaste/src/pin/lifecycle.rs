//! How a pin comes and goes (C# `PinWindow.Lifecycle.cs`, Snipaste's close-versus-destroy
//! model). Every close but a destroy is recoverable: Esc, Ctrl+W, a double-click, the
//! menu's Close, the global Esc, even Alt+F4 hand the manager a `ClosedPin` as the window
//! goes, and the paste hotkey can open it again where it was. Shift+Esc and the menu's
//! Destroy skip that. An image file dropped on the pin replaces what it shows; with Shift
//! it opens a new pin at the drop point.

use std::sync::Arc;

use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::output::closed_pin_history::PinCloseKind;
use screenpaste_core::output::pin_content::{ClosedPin, PinContent};
use screenpaste_core::output::pin_double_click_action::PinDoubleClickAction;
use screenpaste_core::output::pin_drop::{self, PinDropAction};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContextEx};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, KillTimer, SetWindowLongPtrW, WS_EX_TRANSPARENT,
};

use super::layout::round_px;
use super::tasks::PinTask;
use super::{FLASH_TIMER, Pin, manager};
use crate::app::{self, AppCommand};
use crate::gfx;
use crate::win::screen;

/// No IME for pins, so 1-6, W/A/S/D and C arrive as keys; and dropped files are taken.
pub(super) fn prepare_window(hwnd: HWND) {
    // SAFETY: plain calls on our own new window.
    unsafe {
        let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
        DragAcceptFiles(hwnd, true);
    }
}

/// WS_EX_TRANSPARENT on or off: a layered window with it lets every click through.
fn set_transparent(hwnd: HWND, on: bool) {
    // SAFETY: reading and changing our own window's extended style.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let ex = if on {
            ex | WS_EX_TRANSPARENT.0
        } else {
            ex & !WS_EX_TRANSPARENT.0
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
    }
}

/// The keys held right now, whichever app has the keyboard (a drop comes from another app).
fn held_modifiers() -> ModifierKeys {
    // SAFETY: GetAsyncKeyState has no preconditions.
    let down = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
    let mut m = ModifierKeys::NONE;
    if down(VK_SHIFT.0) {
        m |= ModifierKeys::SHIFT;
    }
    if down(VK_CONTROL.0) {
        m |= ModifierKeys::CONTROL;
    }
    if down(VK_MENU.0) {
        m |= ModifierKeys::ALT;
    }
    m
}

/// The files of a drop, in order.
fn dropped_files(drop: HDROP) -> Vec<String> {
    // SAFETY: the HDROP comes with WM_DROPFILES and stays valid until DragFinish; each
    // buffer is sized from the length DragQueryFileW reports.
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        (0..count)
            .filter_map(|i| {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let copied = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                (copied > 0).then(|| String::from_utf16_lossy(&buf[..copied.min(len)]))
            })
            .collect()
    }
}

impl Pin {
    /// Close the window as `kind`. The window still exists here, so where the pin is can be
    /// read back; a thumbnail comes back as the whole pin, where it would have gone.
    pub(super) fn close_as(&mut self, kind: PinCloseKind) {
        if self.closed {
            return;
        }
        let at = self.full_image_top_left();
        let closed = ClosedPin {
            content: self.content.clone(),
            left: round_px(at.x),
            top: round_px(at.y),
            state: self.state,
            settings: Arc::new(app::settings()),
        };
        manager::remember(closed, kind);
        self.tear_down();
        // SAFETY: destroying our own window. Its WM_DESTROY may arrive while this handler
        // is busy, so everything it would do has been done above.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    /// WM_DESTROY: gone some other way than `close_as` (the app exiting).
    pub(super) fn on_destroyed(&mut self) {
        if !self.closed {
            self.tear_down();
        }
    }

    fn tear_down(&mut self) {
        self.closed = true;
        self.close_loupe();
        if self.flash_started.take().is_some() {
            // SAFETY: stopping our own timer.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FLASH_TIMER);
            }
        }
        manager::unregister(self.hwnd);
    }

    /// WM_ACTIVATE: the shadow shows the focus. Losing it ends a modifier tap and turns the
    /// loupe off, as the keys then go elsewhere.
    pub(super) fn on_activate(&mut self, active: bool) {
        if !active {
            self.cancel_taps();
            self.set_loupe(false);
        }
        if self.active != active {
            self.active = active;
            self.redraw();
        }
    }

    /// Let clicks through to the window beneath, or take them again. The frame dims while
    /// they go through, as the pin can then be neither dragged nor right-clicked.
    pub(super) fn set_click_through(&mut self, on: bool) {
        if self.closed || on == self.click_through {
            return;
        }
        self.click_through = on;
        set_transparent(self.hwnd, on);
        self.redraw();
    }

    /// Show `content` instead (a dropped file; the clipboard). The turn, flips, zoom,
    /// opacity and effects stay, and so does the image's top-left, while the window takes
    /// the new image's size. A thumbnail of the old image ends first.
    pub(super) fn replace_content(&mut self, content: PinContent) {
        if self.closed {
            return;
        }
        self.exit_thumbnail();
        let top_left = self.image_rect().top_left();
        self.content = content;
        self.effected = None; // made from the image that is going
        self.forget_shown_pixels();
        self.present(self.state, top_left);
        self.update_loupe();
    }

    // -------------------------------------------------------------- double-click ---
    // A press is dispatched in drag.rs and a double-click lands here: a plain one does what
    // the setting says, with Shift it toggles the thumbnail, with Ctrl each click picks the
    // pin or drops it, and with any other modifier it is two drags.

    /// Run what a double-click with `modifiers` does, or false when it does nothing, so the
    /// press goes on as a single one.
    pub(super) fn on_double_click(&mut self, modifiers: ModifierKeys) -> bool {
        let setting = PinDoubleClickAction::parse(app::settings().pin_double_click_action.as_str());
        match setting.for_click(modifiers) {
            PinDoubleClickAction::Close => {
                self.close_on_double_click();
                true
            }
            PinDoubleClickAction::Thumbnail => {
                self.toggle_thumbnail();
                true
            }
            PinDoubleClickAction::None => false,
        }
    }

    /// Close recoverably, with every pin picked with this one as Esc does. The first time
    /// it says so and asks, once this click is over.
    fn close_on_double_click(&mut self) {
        if app::settings().pin_double_click_tip_shown {
            self.for_group(|p| p.close_as(PinCloseKind::Recoverable));
        } else if !self.asking_double_click {
            self.asking_double_click = true;
            app::post(AppCommand::PinTask(PinTask::AskDoubleClickClose {
                pin: self.key.0,
            }));
        }
    }

    // ---------------------------------------------------------------------- drop ---

    /// WM_DROPFILES: the first file that loads as an image replaces what the pin shows, or
    /// with Shift opens a new pin at the drop point. The drop is over by now, so the app
    /// the files come from is not kept waiting.
    pub(super) fn on_drop_files(&mut self, drop: HDROP) {
        let files = dropped_files(drop);
        // SAFETY: releasing the drop handle WM_DROPFILES handed us, once.
        unsafe { DragFinish(drop) };
        if self.closed || files.is_empty() {
            return;
        }
        let modifiers = held_modifiers();
        let (x, y) = screen::cursor_pos();
        let image = pin_drop::first_loadable(&files, |path| {
            gfx::load_image_file(std::path::Path::new(path)).ok()
        });
        let action = pin_drop::decide(modifiers, image.is_some());
        match (action, image) {
            (PinDropAction::NewPin, Some(image)) => app::post(AppCommand::Pin {
                image: Arc::new(image),
                at: (x, y),
            }),
            (PinDropAction::Replace, Some(image)) => {
                self.replace_content(PinContent::new(Arc::new(image)));
            }
            _ => self.warn(loc::t("img.loadFail")),
        }
    }
}
