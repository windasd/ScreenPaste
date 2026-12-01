//! A pin's outputs (C# `PinWindow.cs` outputs, `ClipboardService.cs`, `FileSaveService.cs`):
//! copy, copy as file, quick save with its white flash, and the hand-off of save-as and
//! print to the app (they open modal dialogs). Each takes the image as the pin shows it, at
//! its own resolution.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use screenpaste_core::image::BgraImage;
use screenpaste_core::output::clipboard_files::{self, LocalTimestamp};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, IWICBitmapFrameEncode,
    WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_R4};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::PWSTR;

use super::tasks::PinTask;
use super::{FLASH_TIMER, Pin};
use crate::app::{self, AppCommand};
use crate::gfx;
use crate::win::{clipboard, paths};

/// Quick save's flash over the image: from this opacity to nothing.
const SAVE_FLASH_OPACITY: f64 = 0.6;
const SAVE_FLASH_MS: f64 = 400.0;
const FLASH_FRAME_MS: u32 = 15;
/// C#'s `JpegBitmapEncoder.QualityLevel = 92`.
const JPEG_QUALITY: f32 = 0.92;

/// "ScreenPaste_20261020_090507": the name a save starts from.
pub(super) fn suggested_name() -> String {
    format!("ScreenPaste_{}", app::file_stamp())
}

/// Write `image` to `path`: JPEG for a .jpg / .jpeg path, PNG otherwise.
pub(super) fn save_image(image: &BgraImage, path: &Path) -> Result<(), String> {
    let jpeg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
    let bytes = if jpeg {
        encode_jpeg(image)
    } else {
        gfx::encode_png(image)
    }
    .map_err(|e| e.message())?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// The opaque BGR rows a JPEG holds: the premultiplied colours as they are, so
/// transparent parts come out black (as WPF's conversion did).
fn bgr_rows(image: &BgraImage) -> Vec<u8> {
    image
        .pixels()
        .chunks_exact(4)
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect()
}

fn encode_jpeg(image: &BgraImage) -> windows::core::Result<Vec<u8>> {
    let factory = gfx::wic()?;
    let pixels = bgr_rows(image);
    let stride = image.width() * 3;
    let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
    let option = PROPBAG2 {
        pstrName: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    };
    let quality = VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_R4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 {
                    fltVal: JPEG_QUALITY,
                },
            }),
        },
    };
    // SAFETY: WIC calls on objects created here; `name`, `option`, `quality` and `pixels`
    // outlive every call that reads them; the HGLOBAL stream frees itself on release.
    unsafe {
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut props: Option<IPropertyBag2> = None;
        encoder.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let Some(bag) = &props {
            let _ = bag.Write(1, &option, &quality);
        }
        frame.Initialize(props.as_ref())?;
        frame.SetSize(image.width(), image.height())?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(image.height(), stride, &pixels)?;
        frame.Commit()?;
        encoder.Commit()?;
        stream_bytes(&stream)
    }
}

/// Everything written to `stream`.
fn stream_bytes(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    // SAFETY: reading back a memory stream into a buffer of its size.
    unsafe {
        let mut size = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; size as usize];
        let mut read = 0u32;
        stream
            .Read(out.as_mut_ptr() as _, out.len() as u32, Some(&mut read))
            .ok()?;
        out.truncate(read as usize);
        Ok(out)
    }
}

fn local_timestamp() -> LocalTimestamp {
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { GetLocalTime() };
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

/// Copy as file: a PNG in `%TEMP%\ScreenPaste`, put on the clipboard as a file drop, so it
/// pastes into Explorer or an upload box. `None` when the file could not be written or the
/// clipboard stayed locked.
fn copy_as_file(image: &BgraImage) -> Option<PathBuf> {
    let dir = paths::temp_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(clipboard_files::clip_file_name(&local_timestamp()));
    save_image(image, &path).ok()?;
    clipboard::set_files(Some(app::main_hwnd()), &[path.as_path()]).then_some(path)
}

/// App startup: delete the copy-as-file PNGs older than a day, on a worker thread. Anything
/// else in the folder (recording intermediates) is left alone. Best effort.
pub fn delete_stale_clips_in_background() {
    let spawned = std::thread::Builder::new()
        .name("stale-clips".into())
        .spawn(delete_stale_clips);
    if let Err(e) = spawned {
        app::log_error(&format!("starting the stale clip cleanup failed: {e}"));
    }
}

fn delete_stale_clips() {
    let Ok(entries) = std::fs::read_dir(paths::temp_dir()) else {
        return; // no folder yet, or unreadable
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if clipboard_files::is_stale_clip(name, modified, now) {
            // In use: the next startup tries again.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl Pin {
    /// Ctrl+C. Carries on when another app keeps the clipboard locked, as the capture's does.
    pub(super) fn copy_image(&mut self) {
        let image = self.rendered_image();
        clipboard::set_image(Some(app::main_hwnd()), &image);
    }

    /// Ctrl+Alt+C.
    pub(super) fn copy_as_file(&mut self) {
        let image = self.rendered_image();
        if copy_as_file(&image).is_none() {
            self.warn(loc::t("copyFile.failed"));
        }
    }

    /// Ctrl+S: the save dialog, from the app.
    pub(super) fn save_as(&mut self) {
        app::post(AppCommand::PinTask(PinTask::SaveAs { pin: self.key.0 }));
    }

    /// Ctrl+P: the print dialog, from the app.
    pub(super) fn print(&mut self) {
        app::post(AppCommand::PinTask(PinTask::Print { pin: self.key.0 }));
    }

    /// A warning about this pin, shown by the app once the handler is done.
    pub(super) fn warn(&self, text: String) {
        app::post(AppCommand::PinTask(PinTask::Warn {
            pin: self.key.0,
            text,
        }));
    }

    /// Ctrl+Shift+S: straight into the default folder, with a short white flash to show it
    /// happened.
    pub(super) fn quick_save(&mut self) {
        let image = self.rendered_image();
        let dir = PathBuf::from(app::settings().save_directory);
        let saved = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| save_image(&image, &dir.join(format!("{}.png", suggested_name()))));
        match saved {
            Ok(()) => self.start_flash(),
            Err(e) => self.warn(loc::tf("pin.saveFailed", &[&e])),
        }
    }

    fn start_flash(&mut self) {
        self.flash_started = Some(Instant::now());
        // SAFETY: a timer on our own window, killed when the flash ends or the pin goes.
        unsafe {
            SetTimer(Some(self.hwnd), FLASH_TIMER, FLASH_FRAME_MS, None);
        }
        self.redraw();
    }

    /// The flash's opacity now (0 when there is none).
    pub(super) fn flash_opacity(&self) -> f64 {
        self.flash_started.map_or(0.0, |start| {
            let t = start.elapsed().as_secs_f64() * 1000.0 / SAVE_FLASH_MS;
            (SAVE_FLASH_OPACITY * (1.0 - t)).max(0.0)
        })
    }

    pub(super) fn on_flash_timer(&mut self) {
        if self.flash_opacity() <= 0.0 {
            self.flash_started = None;
            // SAFETY: stopping our own timer.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), FLASH_TIMER);
            }
        }
        self.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::color::Color;

    #[test]
    fn jpeg_rows_drop_alpha_and_keep_the_colours() {
        let image = BgraImage::filled(2, 1, Color::from_rgb(10, 20, 30));

        assert_eq!(bgr_rows(&image), vec![30, 20, 10, 30, 20, 10]);
    }

    #[test]
    fn a_transparent_pixel_comes_out_black_in_a_jpeg() {
        let image = BgraImage::new(1, 1);

        assert_eq!(bgr_rows(&image), vec![0, 0, 0]);
    }

    #[test]
    fn saves_are_named_after_the_app_and_the_time() {
        let name = suggested_name();

        assert!(name.starts_with("ScreenPaste_"));
        assert_eq!(name.len(), "ScreenPaste_yyyyMMdd_HHmmss".len());
    }
}
