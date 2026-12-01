//! The notification-area icon, its balloons and its context menu.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFY_ICON_INFOTIP_FLAGS, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, LoadIconW, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu,
};
use windows::core::{HSTRING, PCWSTR};

use super::window::instance;

const ICON_ID: u32 = 1;

/// Balloon severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalloonIcon {
    Info,
    Warning,
    Error,
}

fn copy_into(dst: &mut [u16], text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(dst.len() - 1).collect();
    dst[..wide.len()].copy_from_slice(&wide);
    dst[wide.len()] = 0;
}

fn base(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// The exe's icon (resource 1).
pub fn app_icon() -> HICON {
    // SAFETY: loading our own embedded icon resource.
    unsafe { LoadIconW(Some(instance()), PCWSTR(1 as _)).unwrap_or_default() }
}

/// Add the icon; clicks arrive at `hwnd` as `callback_msg` (NOTIFYICON_VERSION_4 layout:
/// the event in LOWORD(lParam)).
pub fn add(hwnd: HWND, callback_msg: u32, tip: &str) -> bool {
    let mut data = base(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = callback_msg;
    data.hIcon = app_icon();
    copy_into(&mut data.szTip, tip);
    // SAFETY: data is fully initialised and sized.
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
            return false;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
    true
}

pub fn set_tip(hwnd: HWND, tip: &str) {
    let mut data = base(hwnd);
    data.uFlags = NIF_TIP;
    copy_into(&mut data.szTip, tip);
    // SAFETY: data is fully initialised and sized.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

pub fn balloon(hwnd: HWND, title: &str, text: &str, icon: BalloonIcon) {
    let mut data = base(hwnd);
    data.uFlags = NIF_INFO;
    copy_into(&mut data.szInfoTitle, title);
    copy_into(&mut data.szInfo, text);
    data.dwInfoFlags = match icon {
        BalloonIcon::Info => NIIF_INFO,
        BalloonIcon::Warning => NIIF_WARNING,
        BalloonIcon::Error => NIIF_ERROR,
    } | NOTIFY_ICON_INFOTIP_FLAGS(0);
    // SAFETY: data is fully initialised and sized.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

pub fn remove(hwnd: HWND) {
    let data = base(hwnd);
    // SAFETY: data is sized; deleting an icon that is gone is harmless.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

/// One entry of the tray menu.
pub enum MenuItem {
    Command {
        id: u32,
        label: String,
        checked: bool,
        enabled: bool,
    },
    Separator,
}

impl MenuItem {
    pub fn command(id: u32, label: impl Into<String>) -> Self {
        MenuItem::Command {
            id,
            label: label.into(),
            checked: false,
            enabled: true,
        }
    }
}

/// Show `items` at the cursor and return the chosen command id (0 for none). Runs a modal
/// menu loop, so call it from the app's command handling, never from inside a window
/// handler that is borrowed.
pub fn show_menu(hwnd: HWND, items: &[MenuItem]) -> u32 {
    // SAFETY: the menu is created, shown and destroyed here; strings outlive AppendMenuW.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        for item in items {
            match item {
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                MenuItem::Command {
                    id,
                    label,
                    checked,
                    enabled,
                } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    let text = HSTRING::from(label.as_str());
                    let _ = AppendMenuW(menu, flags, *id as usize, &text);
                }
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu does not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            p.x,
            p.y,
            Some(0),
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        chosen.0 as u32
    }
}
