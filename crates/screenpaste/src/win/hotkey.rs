//! System-wide hotkeys (`RegisterHotKey`) delivered as `WM_HOTKEY` to the app's window.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

/// Register hotkey `id` on `hwnd`; false when the gesture is invalid or another app holds it.
pub fn register(hwnd: HWND, id: i32, modifiers: u32, vk: u32) -> bool {
    // SAFETY: plain Win32 call; a failure only means the hotkey is unavailable.
    unsafe {
        RegisterHotKey(
            Some(hwnd),
            id,
            HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT,
            vk,
        )
        .is_ok()
    }
}

/// Let hotkey `id` go (a no-op when it was not registered).
pub fn unregister(hwnd: HWND, id: i32) {
    // SAFETY: plain Win32 call.
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
    }
}
