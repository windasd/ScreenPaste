//! Modal file dialogs (save-as and open-image), run from the app's command handling, never
//! inside a window handler.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
    IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR, w};

pub use crate::gfx::ImageFormat;

/// Ask where to save an image, starting in `dir` with `file_name` (no extension); PNG, JPEG
/// or BMP. `None` when cancelled.
pub fn save_image_path(owner: HWND, dir: &Path, file_name: &str) -> Option<PathBuf> {
    let specs = [
        (w!("PNG (*.png)"), w!("*.png")),
        (w!("JPEG (*.jpg)"), w!("*.jpg;*.jpeg")),
        (w!("BMP (*.bmp)"), w!("*.bmp")),
    ]
    .map(|(name, spec)| COMDLG_FILTERSPEC {
        pszName: name,
        pszSpec: spec,
    });
    let name = HSTRING::from(file_name);
    // SAFETY: COM calls on a dialog created here; the strings outlive them, and the result's
    // path is freed with CoTaskMemFree.
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetFileTypes(&specs).ok()?;
        dialog.SetFileTypeIndex(1).ok()?;
        dialog.SetDefaultExtension(w!("png")).ok()?;
        dialog.SetFileName(&name).ok()?;
        if let Ok(options) = dialog.GetOptions() {
            let _ = dialog.SetOptions(options | FOS_OVERWRITEPROMPT);
        }
        if let Ok(folder) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None)
        {
            let _ = dialog.SetFolder(&folder);
        }
        dialog.Show(Some(owner)).ok()?;
        path_of(&dialog.GetResult().ok()?)
    }
}

/// Ask for an image file to open. `filter` is a WPF-style "Name|*.png;*.jpg|..." list.
pub fn open_image_path(owner: HWND, title: &str, filter: &str) -> Option<PathBuf> {
    let parts: Vec<HSTRING> = filter.split('|').map(HSTRING::from).collect();
    let specs: Vec<COMDLG_FILTERSPEC> = parts
        .chunks_exact(2)
        .map(|pair| COMDLG_FILTERSPEC {
            pszName: PCWSTR(pair[0].as_ptr()),
            pszSpec: PCWSTR(pair[1].as_ptr()),
        })
        .collect();
    let title = HSTRING::from(title);
    // SAFETY: as in `save_image_path`.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        if !specs.is_empty() {
            dialog.SetFileTypes(&specs).ok()?;
        }
        dialog.SetTitle(&title).ok()?;
        if let Ok(options) = dialog.GetOptions() {
            let _ = dialog.SetOptions(options | FOS_FILEMUSTEXIST);
        }
        dialog.Show(Some(owner)).ok()?;
        path_of(&dialog.GetResult().ok()?)
    }
}

/// An item's file-system path.
fn path_of(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: the returned string is copied and then freed with CoTaskMemFree.
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path.map(PathBuf::from)
    }
}
