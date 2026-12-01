//! "Run at Windows startup" through the per-user Run key (C# `StartupManager.cs`): a value
//! named ScreenPaste holding the quoted path of the exe. Debug builds use their own value
//! name, so a development build never removes or rewrites the installed app's entry.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn value_name() -> HSTRING {
    HSTRING::from(if cfg!(debug_assertions) {
        "ScreenPaste-dev"
    } else {
        "ScreenPaste"
    })
}

/// Whether the Run key starts ScreenPaste.
pub fn is_enabled() -> bool {
    let name = value_name();
    // SAFETY: asking only whether a string value exists (no buffer).
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            &name,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    }
}

/// Write or remove the Run entry; failures are logged, never fatal.
pub fn set_enabled(enabled: bool) {
    let name = value_name();
    if !enabled {
        // SAFETY: deleting one value under our own user's Run key.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, &name);
        }
        return;
    }
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => {
            crate::app::log_error(&format!("run at startup: {e}"));
            return;
        }
    };
    let command = format!("\"{}\"", exe.display());
    let data: Vec<u8> = command
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut key = HKEY::default();
    // SAFETY: opening (or creating) the Run key for writing, setting one REG_SZ value from
    // a buffer that holds its terminator, and closing the key.
    unsafe {
        let opened = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if opened != ERROR_SUCCESS {
            crate::app::log_error(&format!("run at startup: {opened:?}"));
            return;
        }
        let set = RegSetValueExW(key, &name, None, REG_SZ, Some(&data));
        if set != ERROR_SUCCESS {
            crate::app::log_error(&format!("run at startup: {set:?}"));
        }
        let _ = RegCloseKey(key);
    }
}

/// Make the Run entry match the setting (at startup and when the settings change).
pub fn sync(preferred: bool) {
    if preferred != is_enabled() {
        set_enabled(preferred);
    }
}
