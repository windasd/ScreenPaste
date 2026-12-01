//! The system's Save As dialog (C# `FileSaveService.SaveAs`'s `SaveFileDialog`): PNG or
//! JPEG, starting in a folder with a suggested name. Modal: call it only from the app's
//! command handling.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileSaveDialog, IFileSaveDialog,
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, HSTRING, Result, w};

/// What Show returns when the user cancels: HRESULT_FROM_WIN32(ERROR_CANCELLED).
const CANCELLED: HRESULT = HRESULT::from_components(1, FACILITY_WIN32, ERROR_CANCELLED.0);
const FACILITY_WIN32: u32 = 7;

/// Ask where to save, starting in `folder` with `file_name` (no extension). `Ok(None)` when
/// the user cancels.
pub fn ask_save_path(owner: HWND, folder: &Path, file_name: &str) -> Result<Option<PathBuf>> {
    // The C# app's filter text, as it was.
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("PNG 影像 (*.png)"),
            pszSpec: w!("*.png"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("JPEG 影像 (*.jpg)"),
            pszSpec: w!("*.jpg"),
        },
    ];
    // SAFETY: COM calls on a dialog created here (COM is initialised on the UI thread);
    // the strings outlive the calls, and the returned path is freed after being copied.
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog
            .SetOptions(options | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST)?;
        dialog.SetFileTypes(&filters)?;
        dialog.SetFileTypeIndex(1)?;
        dialog.SetDefaultExtension(w!("png"))?;
        dialog.SetFileName(&HSTRING::from(file_name))?;
        let folder_item: Result<IShellItem> =
            SHCreateItemFromParsingName(&HSTRING::from(folder.to_string_lossy().as_ref()), None);
        if let Ok(item) = folder_item {
            let _ = dialog.SetFolder(&item);
        }
        if let Err(e) = dialog.Show(Some(owner)) {
            if e.code() == CANCELLED {
                return Ok(None);
            }
            return Err(e);
        }
        let item = dialog.GetResult()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as _));
        let path = PathBuf::from(path.map_err(|_| windows::core::Error::empty())?);
        let jpeg = dialog.GetFileTypeIndex().is_ok_and(|i| i == JPEG_TYPE);
        Ok(Some(with_extension(path, jpeg)))
    }
}

/// The filter list's JPEG entry (1-based).
const JPEG_TYPE: u32 = 2;

/// `path` as chosen, given the chosen type's extension when it has none.
fn with_extension(path: PathBuf, jpeg: bool) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension(if jpeg { "jpg" } else { "png" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_extension_takes_the_chosen_type() {
        assert_eq!(
            with_extension(PathBuf::from("C:/a/shot"), true),
            PathBuf::from("C:/a/shot.jpg")
        );
        assert_eq!(
            with_extension(PathBuf::from("C:/a/shot"), false),
            PathBuf::from("C:/a/shot.png")
        );
        assert_eq!(
            with_extension(PathBuf::from("C:/a/shot.jpeg"), false),
            PathBuf::from("C:/a/shot.jpeg")
        );
    }
}
