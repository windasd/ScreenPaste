//! Well-known folders and the files the app keeps in them.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the returned string is freed with CoTaskMemFree after being copied.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

/// The folder name under %AppData%: shared with the C# app in release builds, so settings
/// carry over; separate in debug builds, so testing never touches the real settings.
const CONFIG_FOLDER: &str = if cfg!(debug_assertions) {
    "ScreenPaste-dev"
} else {
    "ScreenPaste"
};

/// `%AppData%\ScreenPaste` (`ScreenPaste-dev` in debug builds).
pub fn config_dir() -> PathBuf {
    known_folder(&FOLDERID_RoamingAppData)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
        .join(CONFIG_FOLDER)
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn crash_log_path() -> PathBuf {
    config_dir().join("crash.log")
}

/// `<Pictures>\ScreenPaste`, the default save folder.
pub fn default_save_dir() -> PathBuf {
    known_folder(&FOLDERID_Pictures)
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join("Pictures")
        })
        .join("ScreenPaste")
}

/// `%TEMP%\ScreenPaste`, for intermediate recordings and copy-as-file PNGs.
pub fn temp_dir() -> PathBuf {
    std::env::temp_dir().join("ScreenPaste")
}
