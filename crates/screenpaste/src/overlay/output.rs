//! The capture's outputs (C# `CaptureOverlayWindow.Output.cs`). Copy, save, quick save, pin,
//! print and copy as a file flatten the annotations onto the area and then leave the capture
//! (not when a save or print dialog is cancelled, or the file could not be copied),
//! remembering the snip for R and , / . (history.rs); V only copies the area's size. Enter, a
//! double-click on the area with no tool and a middle-click inside it run the configurable
//! [`OutputAction`]s, Shift+click on Save quick-saves, and Space shows or hides the toolbar. A
//! snip mode (Ctrl+F1 and the extra hotkeys) runs its output as soon as the area is chosen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use screenpaste_core::editor::output_action::{self, OutputAction};
use screenpaste_core::geom::PixelRect;
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::clipboard_files::{self, LocalTimestamp};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow};

use super::Overlay;
use super::dialogs::{run_later, with_overlay};
use crate::app::{self, AppCommand, CaptureMode};
use crate::gfx;
use crate::win::dialogs::{self as win_dialogs, ImageFormat};
use crate::win::print::{self, Printed};
use crate::win::tray::BalloonIcon;
use crate::win::{self as platform, clipboard, paths};

/// The file name a save suggests, without its extension.
fn suggested_name() -> String {
    format!("ScreenPaste_{}", app::file_stamp())
}

/// Encode `img` as the file's extension asks (PNG, JPEG, BMP) and write it.
pub(super) fn save_to(img: &BgraImage, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = gfx::encode_image(img, ImageFormat::of_path(path)).map_err(|e| e.message())?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// Show our own window again (after a printer's dialog), with the keyboard.
fn show_again(hwnd: HWND) {
    // SAFETY: showing and activating our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Local time to the millisecond, for the copy-as-file name.
fn local_timestamp() -> LocalTimestamp {
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    LocalTimestamp {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
        millisecond: t.wMilliseconds,
    }
}

impl Overlay {
    /// The area was just chosen: a snip mode that ends in an output runs it now.
    pub(super) fn finish_for_mode(&mut self) {
        let action = match self.mode {
            CaptureMode::Copy | CaptureMode::LastAreaCopy | CaptureMode::FullScreenCopy => {
                OutputAction::Copy
            }
            CaptureMode::Pin => OutputAction::Pin,
            CaptureMode::CopyAndPin => OutputAction::CopyAndPin,
            CaptureMode::Normal | CaptureMode::ActiveWindow | CaptureMode::ActiveScreen => {
                OutputAction::None
            }
        };
        self.run_output_action(action);
    }

    /// Run a configurable action (nothing for [`OutputAction::None`]).
    pub(super) fn run_output_action(&mut self, action: OutputAction) {
        match action {
            OutputAction::None => {}
            OutputAction::Copy => self.export(|o, img| {
                // Copy leaves even if another app kept the clipboard locked.
                clipboard::set_image(Some(o.hwnd), img);
            }),
            OutputAction::Pin => self.export(|o, img| o.pin(img)),
            OutputAction::CopyAndPin => self.export(|o, img| {
                clipboard::set_image(Some(o.hwnd), img);
                o.pin(img);
            }),
            OutputAction::QuickSave => self.export(|_, img| quick_save(img)),
            OutputAction::Save => self.save_as(),
        }
    }

    /// Flatten, hand the image to `output`, and leave the capture.
    fn export(&mut self, output: impl FnOnce(&Overlay, &BgraImage)) {
        let Some(img) = self.flatten() else {
            return;
        };
        output(self, &img);
        self.leave(&img);
    }

    /// The output went out: remember the snip and leave (closing keeps the tools' settings).
    pub(super) fn leave(&mut self, img: &BgraImage) {
        self.record_snip(img);
        let area = PixelRect::rounded(&self.selection);
        app::post(AppCommand::AreaSnipped(PixelRect::new(
            area.x + self.screen.x,
            area.y + self.screen.y,
            area.width,
            area.height,
        )));
        self.close();
    }

    /// A pin of the image, over the spot it was captured from.
    fn pin(&self, img: &BgraImage) {
        let at = (
            self.selection.x.round() as i32 + self.screen.x,
            self.selection.y.round() as i32 + self.screen.y,
        );
        app::post(AppCommand::Pin {
            image: Arc::new(img.clone()),
            at,
        });
    }

    /// The Save button or key: ask where (PNG, JPEG or BMP), then leave; a cancelled dialog
    /// keeps editing.
    fn save_as(&mut self) {
        let Some(img) = self.flatten() else {
            return;
        };
        let owner = self.hwnd;
        let dir = PathBuf::from(app::settings().save_directory);
        let name = suggested_name();
        run_later(move || {
            let _ = std::fs::create_dir_all(&dir);
            let Some(path) = win_dialogs::save_image_path(owner, &dir, &name) else {
                return;
            };
            match save_to(&img, &path) {
                Ok(()) => {
                    with_overlay(|o| o.leave(&img));
                }
                Err(e) => platform::message_box(Some(owner), &e, true),
            }
        });
    }

    /// The Save button: Shift+click saves straight into the default folder.
    pub(super) fn save_clicked(&mut self, shift: bool) {
        if shift {
            self.run_output_action(OutputAction::QuickSave);
        } else {
            self.run_output_action(OutputAction::Save);
        }
    }

    /// Ctrl+P: print on one page, then leave; a cancelled dialog keeps editing. Once a
    /// printer is chosen the overlay hides, so a printer's own dialog cannot open behind this
    /// topmost window, and it comes back if the job is cancelled there or fails.
    pub(super) fn print(&mut self) {
        let Some(img) = self.flatten() else {
            return;
        };
        let owner = self.hwnd;
        run_later(move || {
            let hide = || {
                // SAFETY: hiding our own window; shown again unless the job went out.
                unsafe {
                    let _ = ShowWindow(owner, SW_HIDE);
                }
            };
            match print::print_image(owner, &img, &loc::t("app.name"), hide) {
                Ok(Printed::Yes) => {
                    with_overlay(|o| o.leave(&img));
                }
                Ok(Printed::Cancelled) => show_again(owner),
                Err(e) => {
                    show_again(owner);
                    platform::message_box(Some(owner), &loc::tf("print.failed", &[&e]), true);
                }
            }
        });
    }

    /// Ctrl+Alt+C: copy as a PNG file, for Explorer or an upload box.
    pub(super) fn copy_as_file(&mut self) {
        let Some(img) = self.flatten() else {
            return;
        };
        let path = paths::temp_dir().join(clipboard_files::clip_file_name(&local_timestamp()));
        let copied = save_to(&img, &path).is_ok()
            && clipboard::set_files(Some(self.hwnd), &[path.as_path()]);
        if copied {
            self.leave(&img);
            return;
        }
        let owner = self.hwnd;
        run_later(move || platform::message_box(Some(owner), &loc::t("copyFile.failed"), true));
    }

    /// V: copy the area's size ("800x600") and say on the size chip whether it worked.
    pub(super) fn copy_size(&mut self) {
        let r = PixelRect::rounded(&self.selection);
        let copied = clipboard::set_text(
            Some(self.hwnd),
            &output_action::size_text(r.width, r.height),
        );
        self.flash_size_note(loc::t(if copied {
            "size.copied"
        } else {
            "size.copyFailed"
        }));
    }

    /// Space: hide the toolbar to see what it covers, or bring it back below the area.
    pub(super) fn toggle_toolbar(&mut self) {
        self.toolbar_hidden = !self.toolbar_hidden;
        self.toolbar = None; // back below the area when it shows again
        self.relayout_toolbar();
    }
}

/// Quick save: a time-stamped PNG in the save folder, reported in a balloon.
fn quick_save(img: &BgraImage) {
    let dir = PathBuf::from(app::settings().save_directory);
    let path = dir.join(format!("{}.png", suggested_name()));
    let (text, icon) = match save_to(img, &path) {
        Ok(()) => (loc::tf("rec.saved", &[&path.display()]), BalloonIcon::Info),
        Err(e) => (e, BalloonIcon::Error),
    };
    app::post(AppCommand::Balloon { text, icon });
}
