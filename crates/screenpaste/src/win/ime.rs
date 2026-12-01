//! The input method editor for a window: off while the overlay takes letters as shortcut
//! keys, on while a text annotation is typed (C# `InputMethod.SetIsInputMethodEnabled`), with
//! its composition window placed at the caret.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::Ime::{
    CFS_POINT, COMPOSITIONFORM, IACE_DEFAULT, ImmAssociateContextEx, ImmGetContext,
    ImmReleaseContext, ImmSetCompositionWindow,
};

/// Turn the IME on (the system's default context) or off for `hwnd`.
pub fn enable(hwnd: HWND, on: bool) {
    // SAFETY: (dis)associating the default input context of our own window.
    unsafe {
        let _ = ImmAssociateContextEx(hwnd, Default::default(), if on { IACE_DEFAULT } else { 0 });
    }
}

/// Put the IME's composition window at (`x`, `y`) in `hwnd`'s client coordinates.
pub fn place_composition(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: the context is our window's and released right after.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() {
            return;
        }
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y },
            rcArea: RECT::default(),
        };
        let _ = ImmSetCompositionWindow(himc, &form);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}
