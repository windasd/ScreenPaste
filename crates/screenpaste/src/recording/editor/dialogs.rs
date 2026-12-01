//! The editor's modal file dialogs, run from the app's command handling (never from a
//! window handler): where to save (C# `SaveFileDialog`) and which image to stick on (C#
//! `OpenFileDialog`). The colour picker and the discard confirmation are the themed,
//! non-modal windows of `ui`.

use std::path::{Path, PathBuf};

use screenpaste_core::recording::format::RecordingFormat;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileOpenDialog, FileSaveDialog,
    IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR};

/// A .NET-style filter (`"Images (*.png)|*.png|All files (*.*)|*.*"`) as name / pattern pairs.
pub(super) fn filter_pairs(filter: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = filter.split('|').collect();
    parts
        .chunks_exact(2)
        .map(|pair| (pair[0].trim().to_owned(), pair[1].trim().to_owned()))
        .filter(|(name, pattern)| !name.is_empty() && !pattern.is_empty())
        .collect()
}

/// The file the user picked in `dialog` (after `Show` succeeded).
///
/// # Safety
/// `dialog` must have been shown and closed with OK.
unsafe fn picked_path(dialog: &IFileDialog) -> Option<PathBuf> {
    // SAFETY: per the contract the dialog has a result; the returned string is ours to free.
    unsafe {
        let item: IShellItem = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

/// Give `dialog` the filters in `pairs` (the strings must outlive the call).
///
/// # Safety
/// `dialog` must be a live file dialog.
unsafe fn set_filters(dialog: &IFileDialog, pairs: &[(HSTRING, HSTRING)]) {
    let specs: Vec<COMDLG_FILTERSPEC> = pairs
        .iter()
        .map(|(name, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    // SAFETY: the specs point into `pairs`, alive for the call, which copies them.
    unsafe {
        let _ = dialog.SetFileTypes(&specs);
    }
}

/// Ask where to save the export (C# `AskPath`): `file_name` + the format's extension in
/// `folder`, filtered to the format. `None` when cancelled.
pub(super) fn save_path(
    owner: HWND,
    folder: &Path,
    file_name: &str,
    format: RecordingFormat,
) -> Option<PathBuf> {
    let ext = format.extension();
    let pattern = format!("*{ext}");
    let filters = [(
        HSTRING::from(format!("{} ({pattern})", format.token().to_uppercase())),
        HSTRING::from(pattern),
    )];
    // SAFETY: COM is initialised on this (UI) thread; every string outlives its call.
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let base: IFileDialog = dialog.clone().into();
        set_filters(&base, &filters);
        let _ = base.SetDefaultExtension(&HSTRING::from(ext.trim_start_matches('.')));
        let _ = base.SetFileName(&HSTRING::from(file_name));
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
            &HSTRING::from(folder.as_os_str()),
            None,
        ) {
            let _ = base.SetFolder(&item);
        }
        if let Ok(options) = base.GetOptions() {
            let _ = base.SetOptions(options | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        }
        base.Show(Some(owner)).ok()?;
        picked_path(&base)
    }
}

/// Ask for a sticker image (C# `AddSticker`'s `OpenFileDialog`). `None` when cancelled.
pub(super) fn open_image(owner: HWND) -> Option<PathBuf> {
    let filters: Vec<(HSTRING, HSTRING)> = filter_pairs(&loc::t("img.filter"))
        .into_iter()
        .map(|(name, spec)| (HSTRING::from(name), HSTRING::from(spec)))
        .collect();
    // SAFETY: as in `save_path`.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let base: IFileDialog = dialog.clone().into();
        set_filters(&base, &filters);
        let _ = base.SetTitle(&HSTRING::from(loc::t("img.chooseTitle")));
        if let Ok(options) = base.GetOptions() {
            let _ = base.SetOptions(options | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        }
        base.Show(Some(owner)).ok()?;
        picked_path(&base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_filters_split_into_pairs() {
        let pairs = filter_pairs("Images (*.png;*.jpg)|*.png;*.jpg|All files (*.*)|*.*");
        assert_eq!(
            pairs,
            vec![
                ("Images (*.png;*.jpg)".to_owned(), "*.png;*.jpg".to_owned()),
                ("All files (*.*)".to_owned(), "*.*".to_owned()),
            ]
        );
        assert!(filter_pairs("").is_empty());
        assert_eq!(filter_pairs("A|*.a|dangling").len(), 1);
    }
}
