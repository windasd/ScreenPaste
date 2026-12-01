//! A small window framework: one window procedure for every window class, dispatching
//! to a Rust handler kept in the window's `GWLP_USERDATA`.
//!
//! Win32 sends messages re-entrantly (`DestroyWindow`, `SetCapture`, `ShowWindow` ... all
//! send messages to the window that called them). A handler that is already running is
//! borrowed, so such nested messages go to `DefWindowProcW` instead of panicking on the
//! `RefCell`; handlers therefore never open modal loops themselves but post work to the
//! app (see `app::post`). A panic in a handler is caught, logged, and reported to the app,
//! which closes the capture overlay rather than leaving a frozen topmost window.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use screenpaste_core::geom::PixelRect;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW, HICON,
    IDC_ARROW, LoadCursorW, LoadIconW, RegisterClassExW, SetWindowLongPtrW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_NCCREATE, WM_NCDESTROY, WNDCLASS_STYLES, WNDCLASSEXW,
};
use windows::core::{HSTRING, PCWSTR, Result};

/// What a window does with its messages.
pub trait Handler: 'static {
    /// Handle one message; `None` passes it on to `DefWindowProcW`.
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT>;
}

type Shared = Rc<RefCell<dyn Handler>>;

thread_local! {
    static REGISTERED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    /// The handler of the window being created, picked up by its WM_NCCREATE.
    static PENDING: Cell<*mut Shared> = const { Cell::new(std::ptr::null_mut()) };
    /// Called with the panic message when a handler panics.
    static ON_PANIC: RefCell<Option<Box<dyn Fn(HWND, String)>>> = const { RefCell::new(None) };
}

/// The module handle of the running exe.
pub fn instance() -> HINSTANCE {
    // SAFETY: GetModuleHandleW(None) returns the exe's own handle and never fails for it.
    unsafe {
        GetModuleHandleW(None)
            .map(|m| HINSTANCE(m.0))
            .unwrap_or_default()
    }
}

/// Install the callback that hears about a panicking handler.
pub fn set_panic_hook(hook: impl Fn(HWND, String) + 'static) {
    ON_PANIC.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
}

/// How a window class looks; registered once per name.
pub struct ClassSpec {
    pub name: &'static str,
    pub style: WNDCLASS_STYLES,
    /// `None` leaves the cursor to the handler (`WM_SETCURSOR`).
    pub arrow_cursor: bool,
    pub app_icon: bool,
}

impl ClassSpec {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            style: CS_DBLCLKS,
            arrow_cursor: true,
            app_icon: true,
        }
    }
}

/// Register `spec` unless this thread already did.
pub fn register_class(spec: &ClassSpec) -> Result<()> {
    if REGISTERED.with(|r| r.borrow().contains(spec.name)) {
        return Ok(());
    }
    let name = HSTRING::from(spec.name);
    let hinstance = instance();
    // SAFETY: plain Win32 calls with valid arguments; the class name outlives the call.
    unsafe {
        let cursor = if spec.arrow_cursor {
            LoadCursorW(None, IDC_ARROW)?
        } else {
            Default::default()
        };
        let icon = if spec.app_icon {
            LoadIconW(Some(hinstance), PCWSTR(1 as _)).unwrap_or_default()
        } else {
            HICON::default()
        };
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: spec.style,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            hIcon: icon,
            hIconSm: icon,
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    REGISTERED.with(|r| r.borrow_mut().insert(spec.name));
    Ok(())
}

/// Everything `CreateWindowExW` needs besides the handler.
pub struct CreateSpec<'a> {
    pub class: &'a ClassSpec,
    pub title: &'a str,
    pub ex_style: WINDOW_EX_STYLE,
    pub style: WINDOW_STYLE,
    pub bounds: PixelRect,
    pub owner: Option<HWND>,
}

/// Create a window whose messages go to `handler`. The window keeps the handler alive
/// until `WM_NCDESTROY`.
pub fn create<H: Handler>(spec: &CreateSpec<'_>, handler: Rc<RefCell<H>>) -> Result<HWND> {
    register_class(spec.class)?;
    let shared: Shared = handler;
    let boxed = Box::into_raw(Box::new(shared));
    PENDING.with(|p| p.set(boxed));
    let class = HSTRING::from(spec.class.name);
    let title = HSTRING::from(spec.title);
    let b = spec.bounds;
    // SAFETY: valid class and strings; the handler pointer is consumed by WM_NCCREATE.
    let result = unsafe {
        CreateWindowExW(
            spec.ex_style,
            &class,
            &title,
            spec.style,
            b.x,
            b.y,
            b.width,
            b.height,
            spec.owner,
            None,
            Some(instance()),
            None,
        )
    };
    // Not consumed: creation failed before WM_NCCREATE, so free it here.
    let leftover = PENDING.with(|p| p.replace(std::ptr::null_mut()));
    if !leftover.is_null() {
        // SAFETY: the pointer came from Box::into_raw above and was never stored.
        drop(unsafe { Box::from_raw(leftover) });
    }
    result
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: called by Windows with a valid hwnd; GWLP_USERDATA only ever holds a pointer
    // from Box::into_raw in `create`, cleared and freed exactly once on WM_NCDESTROY.
    unsafe {
        if msg == WM_NCCREATE {
            let pending = PENDING.with(|p| p.replace(std::ptr::null_mut()));
            if !pending.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, pending as isize);
            }
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Shared;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let shared = Box::from_raw(ptr);
            if let Ok(mut h) = shared.try_borrow_mut() {
                let _ = catch_unwind(AssertUnwindSafe(|| h.handle(hwnd, msg, wparam, lparam)));
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        // A clone keeps the handler alive if it destroys its own window.
        let shared: Shared = (*ptr).clone();
        let outcome = catch_unwind(AssertUnwindSafe(|| match shared.try_borrow_mut() {
            Ok(mut h) => h.handle(hwnd, msg, wparam, lparam),
            Err(_) => None,
        }));
        match outcome {
            Ok(Some(result)) => result,
            Ok(None) => DefWindowProcW(hwnd, msg, wparam, lparam),
            Err(payload) => {
                let text = panic_text(payload.as_ref());
                ON_PANIC.with(|h| {
                    if let Ok(hook) = h.try_borrow() {
                        if let Some(hook) = hook.as_ref() {
                            hook(hwnd, text);
                        }
                    }
                });
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

/// Low and high signed words of an `LPARAM` (mouse coordinates).
pub fn point_of(lparam: LPARAM) -> (i32, i32) {
    let v = lparam.0 as u32;
    ((v & 0xFFFF) as i16 as i32, (v >> 16) as i16 as i32)
}

/// Pointer-sized user data for a handler that needs a back reference.
pub type UserData = *const c_void;
