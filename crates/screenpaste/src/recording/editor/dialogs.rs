//! The editor's modal dialogs, run from the app's command handling (never from inside a
//! window handler): where to save (C# `SaveFileDialog`), which image to stick on (C#
//! `OpenFileDialog`), a colour (the system colour dialog standing in for C#'s
//! `ColorPickerWindow`, which has no Rust port yet), and whether to discard the recording
//! (C# `ConfirmDiscardDialog`, as a task dialog with a "don't ask again" box).

use std::path::{Path, PathBuf};

use screenpaste_core::color::Color;
use screenpaste_core::recording::format::RecordingFormat;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_POSITION_RELATIVE_TO_WINDOW, TaskDialogIndirect,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileOpenDialog, FileSaveDialog,
    IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
use windows::core::{HSTRING, PCWSTR};

use crate::win::window;

/// The discard choice's button ids.
const DISCARD_ID: i32 = 100;
const KEEP_ID: i32 = 101;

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

/// Ask for a colour, starting from `current`, with `custom` in the dialog's custom slots.
/// The dialog has no opacity, so the result is opaque. `None` when cancelled.
pub(super) fn pick_color(owner: HWND, current: Color, custom: &[Color]) -> Option<Color> {
    let mut slots = [COLORREF(0x00FF_FFFF); 16];
    for (slot, c) in slots.iter_mut().zip(custom) {
        *slot = COLORREF(c.to_colorref());
    }
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(current.to_colorref()),
        lpCustColors: slots.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        lCustData: LPARAM(0),
        ..Default::default()
    };
    // SAFETY: `cc` is sized and points at `slots`, both alive for the modal call.
    let ok = unsafe { ChooseColorW(&mut cc) }.as_bool();
    ok.then(|| {
        let v = cc.rgbResult.0;
        Color::from_rgb(
            (v & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            ((v >> 16) & 0xFF) as u8,
        )
    })
}

/// Ask whether to discard the recording (C# `ConfirmDiscardDialog`): `(discard, don't ask
/// again)`.
pub(super) fn confirm_discard(owner: HWND) -> (bool, bool) {
    let title = HSTRING::from(loc::t("edit.title"));
    let message = HSTRING::from(loc::t("edit.discard"));
    let discard = HSTRING::from(loc::t("dlg.discardYes"));
    let keep = HSTRING::from(loc::t("dlg.discardNo"));
    let dont_ask = HSTRING::from(loc::t("dlg.dontAsk"));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: DISCARD_ID,
            pszButtonText: PCWSTR(discard.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: KEEP_ID,
            pszButtonText: PCWSTR(keep.as_ptr()),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        hInstance: window::instance(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(message.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: DISCARD_ID,
        pszVerificationText: PCWSTR(dont_ask.as_ptr()),
        ..Default::default()
    };
    let mut pressed = 0i32;
    let mut checked = windows::core::BOOL(0);
    // SAFETY: the config and every string it points at live for the modal call.
    let shown =
        unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut checked)) };
    if shown.is_ok() {
        return (pressed == DISCARD_ID, checked.as_bool());
    }
    // No task dialogs (an old common controls library): a plain yes / no box.
    // SAFETY: a modal message box with valid strings.
    let answer = unsafe { MessageBoxW(Some(owner), &message, &title, MB_YESNO | MB_ICONQUESTION) };
    (answer == IDYES, false)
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
