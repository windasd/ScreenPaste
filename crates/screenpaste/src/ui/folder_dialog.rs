//! The folder picker for the save folder (C# `FolderBrowserDialog`): the common item dialog
//! with `FOS_PICKFOLDERS`. Its modal loop runs on a worker thread of its own, so the UI
//! thread's loop (and every window handler) keeps running; the owner is disabled meanwhile,
//! as for any modal dialog, and gets the result as [`WM_UI_FOLDER`](super::WM_UI_FOLDER).

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::HSTRING;

use super::{WM_UI_FOLDER, WindowRef};
use crate::app;

/// Ask for a folder, starting at `initial`; `owner` gets `WM_UI_FOLDER` with a
/// `Box<Option<String>>` (`None`: cancelled or failed).
pub fn pick(owner: HWND, initial: &str) {
    let to = WindowRef::of(owner);
    let initial = initial.trim().to_owned();
    let spawned = std::thread::Builder::new()
        .name("folder-picker".to_owned())
        .spawn(move || {
            // SAFETY: COM is initialised for this thread for the dialog's life and
            // uninitialised after (the dialog's objects are dropped before).
            let picked = unsafe {
                if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                    None
                } else {
                    let picked = show(to.hwnd(), &initial);
                    CoUninitialize();
                    picked
                }
            };
            to.post(WM_UI_FOLDER, picked);
        });
    if let Err(e) = spawned {
        app::log_error(&format!("folder picker: {e}"));
    }
}

/// The modal dialog itself (on the worker thread).
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn show(owner: HWND, initial: &str) -> Option<String> {
    // SAFETY: per the caller; every COM object here is released before returning.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        if !initial.is_empty() {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(initial),
                None::<&IBindCtx>,
            ) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        // An error here is the user cancelling.
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path
    }
}
