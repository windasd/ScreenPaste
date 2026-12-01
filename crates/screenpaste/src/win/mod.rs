//! The Win32 platform layer: windows, the screen, hotkeys, the tray, the clipboard and the
//! odds and ends (keyboard state, the system theme and language, the single-instance lock).

pub mod clipboard;
pub mod cursor;
pub mod dialogs;
pub mod hotkey;
pub mod ime;
pub mod paths;
pub mod print;
pub mod save_dialog;
pub mod screen;
pub mod startup;
pub mod tray;
pub mod window;

use screenpaste_core::input::key::{Key, ModifierKeys};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MESSAGEBOX_STYLE, MessageBoxW,
    SW_SHOWNORMAL,
};
use windows::core::{HSTRING, w};

/// PerMonitorV2: every window gets physical pixels and WM_DPICHANGED. The manifest says
/// the same; this covers a missing manifest.
pub fn set_dpi_awareness() {
    // SAFETY: called before any window exists; failure means the manifest already set it.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Take the single-instance lock; `None` when another ScreenPaste holds it. The handle
/// must be kept for the life of the process.
pub fn single_instance(name: &str) -> Option<HANDLE> {
    // SAFETY: creating a named mutex; GetLastError is read right after.
    unsafe {
        let handle = CreateMutexW(None, true, &HSTRING::from(name)).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return None;
        }
        Some(handle)
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState has no preconditions.
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

/// The modifiers held right now (for the message being handled).
pub fn modifiers() -> ModifierKeys {
    let mut m = ModifierKeys::NONE;
    if key_down(VK_CONTROL) {
        m |= ModifierKeys::CONTROL;
    }
    if key_down(VK_SHIFT) {
        m |= ModifierKeys::SHIFT;
    }
    if key_down(VK_MENU) {
        m |= ModifierKeys::ALT;
    }
    if key_down(VK_LWIN) || key_down(VK_RWIN) {
        m |= ModifierKeys::WINDOWS;
    }
    m
}

/// The character a key types unshifted on the current keyboard layout ("[" for
/// OemOpenBrackets on a US layout), for showing punctuation shortcuts.
pub fn key_text(key: Key) -> Option<String> {
    let vk = key.to_vk();
    if vk == 0 {
        return None;
    }
    // SAFETY: MapVirtualKeyW has no preconditions.
    let ch = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    char::from_u32(ch)
        .filter(|c| !c.is_control())
        .map(|c| c.to_string())
}

/// True when the OS apps theme is dark.
pub fn system_prefers_dark() -> bool {
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: reading one DWORD into a sized buffer.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut _ as _),
            Some(&mut size),
        )
        .is_ok()
    };
    ok && value == 0
}

/// Give a window a dark or light title bar.
pub fn style_title_bar(hwnd: HWND, dark: bool) {
    let value: i32 = dark.into();
    // SAFETY: setting a documented DWM attribute with a sized value.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const _ as _,
            4,
        );
    }
}

/// The OS UI language as a culture name ("zh-TW", "en-US").
pub fn ui_culture() -> String {
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH long.
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// Open a folder, file or URL with its default handler.
pub fn shell_open(target: &str) {
    // SAFETY: ShellExecuteW with valid strings; failure is ignored (nothing to open).
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// A blocking message box (only from the app's command handling).
pub fn message_box(owner: Option<HWND>, text: &str, error: bool) {
    let icon: MESSAGEBOX_STYLE = if error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: modal message box with valid strings.
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(text),
            w!("ScreenPaste"),
            MB_OK | icon | MB_SETFOREGROUND,
        );
    }
}
