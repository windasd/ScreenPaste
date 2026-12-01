//! The settings windows and the small dialogs (C# `Settings/*Window.cs`, the colour picker,
//! the confirm-discard and custom snip dialogs), built from the Win32 standard controls
//! (common controls v6, enabled by the manifest).
//!
//! Every window is modeless and opened once: opening it again brings the open one to the
//! front. None of them runs a modal loop, so they are safe to open from a window handler;
//! the colour picker and the confirm-discard dialog report through a callback instead of a
//! return value, and disable their owner meanwhile as a modal dialog would. The app's
//! message loop hands their keyboard input to [`translate_dialog_message`] for Tab, Enter
//! and Esc.

pub mod about;
pub mod color_picker;
pub mod confirm_discard;
mod controls;
pub mod custom_snip;
mod folder_dialog;
mod form;
mod http;
mod key_bindings;
mod keys;
mod layout;
mod notice;
pub mod settings_window;
mod shortcut_section;
mod spectrum;
mod theme;
mod tool_defaults;
pub mod update;
mod update_window;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use screenpaste_core::geom::PixelRect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GA_ROOT, GetAncestor, GetCursorPos, GetWindowRect, HWND_MESSAGE,
    IsDialogMessageW, IsIconic, IsWindow, MSG, PostMessageW, SW_RESTORE, SW_SHOW, SendMessageW,
    SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_KEYDOWN, WS_CAPTION,
    WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::Result;

use crate::win::window::{self, ClassSpec, CreateSpec, Handler};

/// A key field changed: `wParam` is the field (sent to its top-level window).
pub(crate) const WM_UI_KEYBOX: u32 = WM_APP + 0x100;
/// Follow the theme setting again (posted to every open window).
pub(crate) const WM_UI_THEME: u32 = WM_APP + 0x101;
/// The in-app keys were saved: the settings window checks its warnings again.
pub(crate) const WM_UI_KEYS_SAVED: u32 = WM_APP + 0x102;
/// A folder was picked: `lParam` is a `Box<Option<String>>` ([`take_posted`]).
pub(crate) const WM_UI_FOLDER: u32 = WM_APP + 0x103;
/// An update check finished: `lParam` is a `Box<update::CheckDone>`.
pub(crate) const WM_UI_CHECKED: u32 = WM_APP + 0x104;
/// An installer download finished: `lParam` is a `Box<Result<PathBuf, String>>`.
pub(crate) const WM_UI_DOWNLOADED: u32 = WM_APP + 0x105;
/// A colour was picked for a swatch: `lParam` is a `Box<(usize, color_picker::Picked)>`.
pub(crate) const WM_UI_PICKED: u32 = WM_APP + 0x107;
/// `WM_SIZE`'s wParam for a minimized window.
pub(crate) const SIZE_MINIMIZED: usize = 1;
/// The focus moved with Tab: `wParam` is the control that has it (sent to its window).
pub(crate) const WM_UI_FOCUSED: u32 = WM_APP + 0x108;
/// Run the calls [`defer`] queued.
const WM_UI_DEFER: u32 = WM_APP + 0x106;

/// The windows that are opened once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Which {
    Settings,
    KeyBindings,
    ToolDefaults,
    About,
    Update,
    Notice,
    CustomSnip,
    ColorPicker,
    ConfirmDiscard,
}

thread_local! {
    static OPEN: RefCell<HashMap<Which, HWND>> = RefCell::new(HashMap::new());
    static SINK: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static DEFERRED: RefCell<VecDeque<Box<dyn FnOnce()>>> = RefCell::new(VecDeque::new());
}

/// The open window of `which`, if any.
pub(crate) fn existing(which: Which) -> Option<HWND> {
    let hwnd = OPEN.with(|o| o.borrow().get(&which).copied())?;
    // SAFETY: IsWindow only checks the handle.
    unsafe { IsWindow(Some(hwnd)) }.as_bool().then_some(hwnd)
}

/// Bring the open window of `which` to the front; false when there is none.
pub(crate) fn activate_existing(which: Which) -> bool {
    let Some(hwnd) = existing(which) else {
        return false;
    };
    // SAFETY: restoring and activating our own window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

pub(crate) fn register(which: Which, hwnd: HWND) {
    OPEN.with(|o| o.borrow_mut().insert(which, hwnd));
}

/// Forget `hwnd` as the open window of `which` (it is closing).
pub(crate) fn unregister(which: Which, hwnd: HWND) {
    OPEN.with(|o| {
        let mut open = o.borrow_mut();
        if open.get(&which) == Some(&hwnd) {
            open.remove(&which);
        }
    });
}

fn is_open_window(hwnd: HWND) -> bool {
    OPEN.with(|o| o.borrow().values().any(|&h| h == hwnd))
}

/// Give a UI window's keyboard message to `IsDialogMessage` (Tab moves the focus, Enter
/// presses the default button, Esc cancels). True when it was handled; the caller then
/// neither translates nor dispatches it.
pub fn translate_dialog_message(msg: &MSG) -> bool {
    if msg.hwnd.is_invalid() {
        return false;
    }
    // SAFETY: plain queries on a window handle from our own queue.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if root.is_invalid() || !is_open_window(root) {
        return false;
    }
    // SAFETY: as above; IsDialogMessage dispatches the message itself when it takes it.
    let taken = unsafe { IsDialogMessageW(root, msg).as_bool() };
    if taken && msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_TAB.0) {
        // Tab moved the focus: the window scrolls the control into view (a slider or a
        // link says nothing itself when it gets the focus).
        // SAFETY: telling our own window, outside any of its handlers, where the focus is.
        unsafe {
            let focus = GetFocus();
            SendMessageW(
                root,
                WM_UI_FOCUSED,
                Some(WPARAM(focus.0 as usize)),
                Some(LPARAM(0)),
            );
        }
    }
    taken
}

/// The theme setting changed: every open window follows it.
pub fn refresh_theme() {
    let open: Vec<HWND> = OPEN.with(|o| o.borrow().values().copied().collect());
    for hwnd in open {
        // SAFETY: posting to our own window; a closed one just misses it.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_UI_THEME, WPARAM(0), LPARAM(0));
        }
    }
}

/// A window handle that can cross to a worker thread, to post its result back.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowRef(isize);

impl WindowRef {
    pub fn of(hwnd: HWND) -> WindowRef {
        WindowRef(hwnd.0 as isize)
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.0 as _)
    }

    /// Post `msg` with `value` boxed in `lParam`; the receiver takes it with
    /// [`take_posted`]. When the window is gone the value is dropped here.
    pub fn post<T: Send + 'static>(self, msg: u32, value: T) -> bool {
        let raw = Box::into_raw(Box::new(value));
        // SAFETY: posting a pointer the receiver turns back into its Box exactly once.
        let posted = unsafe {
            PostMessageW(Some(self.hwnd()), msg, WPARAM(0), LPARAM(raw as isize)).is_ok()
        };
        if !posted {
            // SAFETY: the message was not posted, so nobody else owns the pointer.
            drop(unsafe { Box::from_raw(raw) });
        }
        posted
    }
}

/// The value a worker posted with [`WindowRef::post`].
///
/// # Safety
/// `lparam` must come from `WindowRef::post::<T>` for this message, taken only once.
pub(crate) unsafe fn take_posted<T>(lparam: LPARAM) -> Box<T> {
    // SAFETY: per the caller.
    unsafe { Box::from_raw(lparam.0 as *mut T) }
}

/// What a top-level UI window is like.
pub(crate) struct Frame<'a> {
    pub class: &'static ClassSpec,
    pub title: &'a str,
    pub resizable: bool,
    pub topmost: bool,
    /// A small-caption tool window kept off the taskbar.
    pub tool: bool,
    pub owner: Option<HWND>,
}

/// Create a top-level UI window (hidden, 1x1) on the monitor of its owner or of the cursor,
/// so its first DPI is the one it will show at.
pub(crate) fn create_frame<H: Handler>(frame: &Frame<'_>, handler: Rc<RefCell<H>>) -> Result<HWND> {
    controls::init_common_controls();
    let mut style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    if frame.resizable {
        style |= WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX;
    } else if frame.owner.is_none() && !frame.tool {
        style |= WS_MINIMIZEBOX;
    }
    let mut ex = WS_EX_CONTROLPARENT;
    if frame.topmost {
        ex |= WS_EX_TOPMOST;
    }
    if frame.tool {
        ex |= WS_EX_TOOLWINDOW;
    }
    let (x, y) = start_point(frame.owner);
    window::create(
        &CreateSpec {
            class: frame.class,
            title: frame.title,
            ex_style: WINDOW_EX_STYLE(ex.0),
            style,
            bounds: PixelRect::new(x, y, 1, 1),
            owner: frame.owner,
        },
        handler,
    )
}

/// The centre of `owner`, or the cursor.
fn start_point(owner: Option<HWND>) -> (i32, i32) {
    // SAFETY: reading a window rectangle or the cursor position.
    unsafe {
        if let Some(owner) = owner {
            let mut rc = RECT::default();
            if GetWindowRect(owner, &mut rc).is_ok() {
                return ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        (p.x, p.y)
    }
}

/// Show a built window, bring it to the front and focus `focus` (outside any handler, so
/// the window's own handler sees the messages this sends).
pub(crate) fn show(hwnd: HWND, focus: Option<HWND>) {
    // Deferred: opened from another window's handler (the settings window opening the key
    // bindings, the overlay opening the colour picker), that window would not hear that it
    // was deactivated.
    defer(move || {
        // SAFETY: showing and focusing our own window (a closed one ignores it).
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            if let Some(f) = focus {
                let _ = SetFocus(Some(f));
            }
        }
    });
}

/// Destroy one of our windows (its handler must already have done its cleanup: messages
/// this sends to a window whose handler is running are not seen by it).
pub(crate) fn destroy(hwnd: HWND) {
    // SAFETY: destroying our own window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// A `WM_COMMAND`'s control id and notification code.
pub(crate) fn command_of(wparam: WPARAM) -> (i32, u32) {
    (
        (wparam.0 & 0xFFFF) as i32,
        ((wparam.0 >> 16) & 0xFFFF) as u32,
    )
}

// ------------------------------------------------------------------------- sink ---

const SINK_CLASS: ClassSpec = ClassSpec {
    app_icon: false,
    ..ClassSpec::new("ScreenPaste.UiSink")
};

/// The hidden message-only window that hears finished update checks and runs deferred
/// calls (made on first use).
pub(crate) fn sink() -> Result<HWND> {
    let existing = SINK.with(Cell::get);
    // SAFETY: IsWindow only checks the handle.
    if !existing.is_invalid() && unsafe { IsWindow(Some(existing)) }.as_bool() {
        return Ok(existing);
    }
    let hwnd = window::create(
        &CreateSpec {
            class: &SINK_CLASS,
            title: "",
            ex_style: WINDOW_EX_STYLE(0),
            style: WINDOW_STYLE(0),
            bounds: PixelRect::new(0, 0, 0, 0),
            owner: Some(HWND_MESSAGE),
        },
        Rc::new(RefCell::new(Sink)),
    )?;
    SINK.with(|s| s.set(hwnd));
    Ok(hwnd)
}

/// Run `call` on one of the next messages, outside whatever handler is running now: the
/// callbacks of the colour picker and the confirm dialog go through here, so a caller's
/// own `RefCell` is never borrowed twice.
pub(crate) fn defer(call: impl FnOnce() + 'static) {
    DEFERRED.with(|d| d.borrow_mut().push_back(Box::new(call)));
    match sink() {
        // SAFETY: posting to our own window; the queue is drained on its next message.
        Ok(h) => unsafe {
            let _ = PostMessageW(Some(h), WM_UI_DEFER, WPARAM(0), LPARAM(0));
        },
        Err(e) => {
            // Without the sink nothing would ever run them: run them now instead.
            crate::app::log_error(&format!("deferring a UI call failed: {e}"));
            run_deferred();
        }
    }
}

fn run_deferred() {
    while let Some(call) = DEFERRED.with(|d| d.borrow_mut().pop_front()) {
        call();
    }
}

struct Sink;

impl Handler for Sink {
    fn handle(&mut self, _: HWND, msg: u32, _: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_UI_DEFER => {
                run_deferred();
                Some(LRESULT(0))
            }
            WM_UI_CHECKED => {
                // SAFETY: WM_UI_CHECKED is only posted by update::check with a CheckDone.
                let done = unsafe { take_posted::<update::CheckDone>(lparam) };
                update::checked(*done);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}
