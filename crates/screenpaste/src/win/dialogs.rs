//! Modal dialogs for the overlay, run from the app's command handling (never inside a window
//! handler): a confirmation with "don't ask again" (C# `ConfirmDiscardDialog`, here a task
//! dialog), the save-as and open-image file dialogs, and the system colour picker.

use std::path::{Path, PathBuf};

use screenpaste_core::color::Color;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_POSITION_RELATIVE_TO_WINDOW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
    IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, s, w};

const CONFIRM_ID: i32 = 100;
const DECLINE_ID: i32 = 101;

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConfirmAnswer {
    pub confirmed: bool,
    pub dont_ask_again: bool,
}

type TaskDialogIndirectFn =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Ask a yes / no question with a "don't ask again" box, owned by `owner`.
pub fn confirm(
    owner: HWND,
    title: &str,
    message: &str,
    confirm: &str,
    decline: &str,
    dont_ask: &str,
) -> ConfirmAnswer {
    // TaskDialogIndirect lives in common controls v6 only, which the app's manifest selects;
    // it is looked up at run time so a binary without the manifest (the tests) still loads.
    // SAFETY: loading a system DLL and reading an export by name.
    let proc = unsafe {
        LoadLibraryW(w!("comctl32.dll"))
            .ok()
            .and_then(|m| GetProcAddress(m, s!("TaskDialogIndirect")))
    };
    let Some(proc) = proc else {
        return confirm_with_message_box(owner, title, message);
    };
    // SAFETY: the export has exactly this signature.
    let task_dialog: TaskDialogIndirectFn = unsafe { std::mem::transmute(proc) };
    let (h_title, h_message) = (HSTRING::from(title), HSTRING::from(message));
    let (confirm, decline, dont_ask) = (
        HSTRING::from(confirm),
        HSTRING::from(decline),
        HSTRING::from(dont_ask),
    );
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: CONFIRM_ID,
            pszButtonText: PCWSTR(confirm.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: DECLINE_ID,
            pszButtonText: PCWSTR(decline.as_ptr()),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: w!("ScreenPaste"),
        pszMainInstruction: PCWSTR(h_title.as_ptr()),
        pszContent: PCWSTR(h_message.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: CONFIRM_ID,
        pszVerificationText: PCWSTR(dont_ask.as_ptr()),
        ..Default::default()
    };
    let mut button = 0i32;
    let mut checked = BOOL(0);
    // SAFETY: every string and the button array outlive the modal call.
    let ok =
        unsafe { task_dialog(&config, &mut button, std::ptr::null_mut(), &mut checked) }.is_ok();
    if !ok {
        return confirm_with_message_box(owner, title, message);
    }
    ConfirmAnswer {
        confirmed: button == CONFIRM_ID,
        // Saved whatever the answer, as the C# dialog did.
        dont_ask_again: checked.as_bool(),
    }
}

fn confirm_with_message_box(owner: HWND, title: &str, message: &str) -> ConfirmAnswer {
    let text = HSTRING::from(format!("{title}\n\n{message}"));
    // SAFETY: a modal message box with valid strings.
    let answer = unsafe {
        MessageBoxW(
            Some(owner),
            &text,
            w!("ScreenPaste"),
            MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    };
    ConfirmAnswer {
        confirmed: answer == IDYES,
        dont_ask_again: false,
    }
}

/// The system colour picker, starting at `initial`; the chosen colour (opaque), or `None`
/// when cancelled.
pub fn choose_color(owner: HWND, initial: Color, custom: &[Color]) -> Option<Color> {
    let to_ref = |c: Color| COLORREF(u32::from(c.r) | u32::from(c.g) << 8 | u32::from(c.b) << 16);
    let mut slots = [COLORREF(0x00FF_FFFF); 16];
    for (slot, c) in slots.iter_mut().zip(custom) {
        *slot = to_ref(*c);
    }
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: to_ref(initial),
        lpCustColors: slots.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    // SAFETY: cc and the custom colour slots outlive the modal call.
    if !unsafe { ChooseColorW(&mut cc) }.as_bool() {
        return None;
    }
    let v = cc.rgbResult.0;
    Some(Color::from_rgb(
        (v & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        ((v >> 16) & 0xFF) as u8,
    ))
}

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
