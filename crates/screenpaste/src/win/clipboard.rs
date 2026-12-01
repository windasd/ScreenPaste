//! The Windows clipboard (C# `ClipboardService.cs` and the clipboard half of
//! `ClipboardPinSource.cs`): images (as a DIB plus PNG, so both old apps and browsers can
//! paste them), text, files (copy as file), and reading whatever the clipboard holds back
//! as a pin's content through `clipboard_pin_source`.

use std::path::Path;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::image::BgraImage;
use screenpaste_core::output::clipboard_format_picker as picker;
use screenpaste_core::output::clipboard_pin_source::{
    self, ClipboardData, ClipboardPin, DecodedImage, ImageDecoder,
};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
    HBITMAP, ReleaseDC,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppBGRA, IWICPixelFormatInfo2, WICBitmapDitherTypeNone,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_TEXT, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::{HSTRING, Interface, w};

use crate::gfx;

/// Formats from this id on are registered by name.
const FIRST_REGISTERED_FORMAT: u32 = 0xC000;

/// Holds the clipboard open; closes it when dropped.
struct Open;

impl Open {
    fn new(owner: Option<HWND>) -> Option<Open> {
        // The clipboard may be held briefly by another app: retry a few times.
        for _ in 0..10 {
            // SAFETY: plain Win32 call; closed in Drop.
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Open);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn global_from(bytes: &[u8]) -> Option<HGLOBAL> {
    // SAFETY: the allocation is sized for `bytes`, unlocked before handing it over, and
    // freed here when it cannot be filled.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Some(h)
    }
}

/// Put `bytes` on the open clipboard as `format`. The system owns the memory once it took
/// it; memory it refused is freed here.
fn hand_over(_open: &Open, format: u32, bytes: &[u8]) -> bool {
    let Some(h) = global_from(bytes) else {
        return false;
    };
    // SAFETY: the clipboard is open (`_open`); on failure the HGLOBAL is still ours.
    unsafe {
        if SetClipboardData(format, Some(HANDLE(h.0))).is_ok() {
            return true;
        }
        let _ = GlobalFree(Some(h));
    }
    false
}

/// Empty the open clipboard, taking it over for what follows.
fn empty(_open: &Open) {
    // SAFETY: the clipboard is open (`_open`).
    unsafe {
        let _ = EmptyClipboard();
    }
}

fn png_format() -> u32 {
    // SAFETY: registering a format name is always allowed.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// A bottom-up 32-bit DIB (BITMAPINFOHEADER + pixels) of an image. Alpha is kept, but
/// most apps reading CF_DIB ignore it, which suits opaque screenshots.
fn dib_bytes(image: &BgraImage) -> Vec<u8> {
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: image.width() as i32,
        biHeight: image.height() as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: image.byte_len() as u32,
        ..Default::default()
    };
    let mut out = Vec::with_capacity(std::mem::size_of::<BITMAPINFOHEADER>() + image.byte_len());
    // SAFETY: BITMAPINFOHEADER is plain old data.
    out.extend_from_slice(unsafe {
        std::slice::from_raw_parts(
            &header as *const _ as *const u8,
            std::mem::size_of::<BITMAPINFOHEADER>(),
        )
    });
    let stride = image.stride();
    for row in (0..image.height() as usize).rev() {
        out.extend_from_slice(&image.pixels()[row * stride..(row + 1) * stride]);
    }
    out
}

/// Put an image on the clipboard as CF_DIB and PNG. False when the clipboard is busy.
pub fn set_image(owner: Option<HWND>, image: &BgraImage) -> bool {
    let png = gfx::encode_png(image).ok();
    let dib = dib_bytes(image);
    let Some(open) = Open::new(owner) else {
        return false;
    };
    empty(&open);
    let dib_ok = hand_over(&open, u32::from(CF_DIB.0), &dib);
    let png_ok = png
        .as_deref()
        .is_some_and(|png| hand_over(&open, png_format(), png));
    dib_ok || png_ok
}

/// Put files on the clipboard as a file drop (Explorer pastes them, upload boxes take
/// them). False when the clipboard is busy.
pub fn set_files(owner: Option<HWND>, paths: &[&Path]) -> bool {
    let bytes = hdrop_bytes(paths);
    let Some(open) = Open::new(owner) else {
        return false;
    };
    empty(&open);
    hand_over(&open, u32::from(CF_HDROP.0), &bytes)
}

/// Put text on the clipboard.
pub fn set_text(owner: Option<HWND>, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
    let Some(open) = Open::new(owner) else {
        return false;
    };
    empty(&open);
    hand_over(&open, u32::from(CF_UNICODETEXT.0), &bytes)
}

/// CF_HDROP's data for `paths`: a DROPFILES header, then the wide paths, each
/// NUL-terminated, and one more NUL ending the list.
fn hdrop_bytes(paths: &[&Path]) -> Vec<u8> {
    let header_size = std::mem::size_of::<DROPFILES>() as u32;
    let mut out = Vec::new();
    out.extend_from_slice(&header_size.to_le_bytes()); // pFiles
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    out.extend_from_slice(&0i32.to_le_bytes()); // fNC
    out.extend_from_slice(&1i32.to_le_bytes()); // fWide
    for path in paths {
        for unit in path.as_os_str().to_string_lossy().encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// The clipboard's change counter.
pub fn sequence_number() -> u32 {
    // SAFETY: no preconditions.
    unsafe { GetClipboardSequenceNumber() }
}

fn read_global(h: HANDLE) -> Option<Vec<u8>> {
    // SAFETY: the handle belongs to the open clipboard; locked only while copying.
    unsafe {
        let g = HGLOBAL(h.0);
        let size = GlobalSize(g);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        if size == 0 {
            let _ = GlobalUnlock(g);
            return None;
        }
        let bytes = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(bytes)
    }
}

// ------------------------------------------------------------------ reading ---

/// WPF's name for a standard clipboard format, as `clipboard_format_picker` knows them.
fn standard_format_name(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "Text",
        2 => picker::BITMAP_FORMAT,
        7 => "OEMText",
        8 => picker::DIB_FORMAT,
        13 => "UnicodeText",
        15 => picker::FILE_DROP_FORMAT,
        17 => picker::DIB_V5_FORMAT,
        _ => return None,
    })
}

/// The standard format WPF calls `name`, ignoring case.
fn standard_format_id(name: &str) -> Option<u32> {
    [1, 2, 7, 8, 13, 15, 17]
        .into_iter()
        .find(|&id| standard_format_name(id).is_some_and(|n| n.eq_ignore_ascii_case(name)))
}

fn utf16_until_nul(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&wide)
}

fn bytes_until_nul(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

/// The clipboard, held open while a pin's content is read from it.
struct ClipboardReader {
    _open: Open,
}

impl ClipboardReader {
    fn data(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open while `self` lives.
        unsafe {
            IsClipboardFormatAvailable(format).ok()?;
            GetClipboardData(format).ok().and_then(read_global)
        }
    }

    fn format_name(id: u32) -> Option<String> {
        if let Some(name) = standard_format_name(id) {
            return Some(name.to_owned());
        }
        if id < FIRST_REGISTERED_FORMAT {
            return None;
        }
        let mut buf = [0u16; 256];
        // SAFETY: the buffer is sized for the call.
        let n = unsafe { GetClipboardFormatNameW(id, &mut buf) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }

    fn format_id(name: &str) -> Option<u32> {
        standard_format_id(name).or_else(|| {
            // SAFETY: registering (or looking up) a format name is always allowed.
            let id = unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
            (id != 0).then_some(id)
        })
    }
}

impl ClipboardData for ClipboardReader {
    fn formats(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut id = 0;
        loop {
            // SAFETY: the clipboard is open while `self` lives.
            id = unsafe { EnumClipboardFormats(id) };
            if id == 0 {
                break;
            }
            names.extend(Self::format_name(id));
        }
        names
    }

    fn file_drop(&self) -> Option<Vec<String>> {
        // SAFETY: the clipboard is open; the HDROP is only read while it stays so, with
        // buffers sized from the lengths DragQueryFileW reports.
        unsafe {
            let handle = GetClipboardData(u32::from(CF_HDROP.0)).ok()?;
            let drop = HDROP(handle.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let files = (0..count)
                .filter_map(|i| {
                    let len = DragQueryFileW(drop, i, None) as usize;
                    let mut buf = vec![0u16; len + 1];
                    let copied = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    (copied > 0).then(|| String::from_utf16_lossy(&buf[..copied.min(len)]))
                })
                .collect();
            Some(files)
        }
    }

    fn stream(&self, format: &str) -> Option<Vec<u8>> {
        self.data(Self::format_id(format)?)
    }

    fn bitmap(&self) -> Option<Arc<BgraImage>> {
        // SAFETY: the clipboard is open; the bitmap is only read, into a buffer sized from
        // its own dimensions.
        unsafe {
            let handle = GetClipboardData(u32::from(CF_BITMAP.0)).ok()?;
            let bitmap = HBITMAP(handle.0);
            let mut info = BITMAP::default();
            let size = std::mem::size_of::<BITMAP>() as i32;
            if GetObjectW(bitmap.into(), size, Some(&mut info as *mut _ as _)) == 0 {
                return None;
            }
            let (w, h) = (info.bmWidth, info.bmHeight.abs());
            if w <= 0 || h <= 0 {
                return None;
            }
            let mut header = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; w as usize * h as usize * 4];
            let screen = GetDC(None);
            let rows = GetDIBits(
                screen,
                bitmap,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as _),
                &mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            if rows <= 0 {
                return None;
            }
            let mut image = BgraImage::from_pixels(w as u32, h as u32, pixels)?;
            image.make_opaque();
            Some(Arc::new(image))
        }
    }

    fn text(&self) -> Option<String> {
        if let Some(bytes) = self.data(CF_UNICODETEXT.0 as u32) {
            return Some(utf16_until_nul(&bytes));
        }
        let bytes = self.data(u32::from(CF_TEXT.0))?;
        let ansi = bytes_until_nul(&bytes);
        // SAFETY: sizing, then converting into a buffer of that size.
        unsafe {
            let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
            let n = MultiByteToWideChar(CP_ACP, flags, ansi, None);
            let mut wide = vec![0u16; n.max(0) as usize];
            let n = MultiByteToWideChar(CP_ACP, flags, ansi, Some(&mut wide));
            Some(String::from_utf16_lossy(&wide[..n.max(0) as usize]))
        }
    }

    fn html(&self) -> Option<String> {
        let bytes = self.data(Self::format_id(picker::HTML_FORMAT)?)?;
        Some(String::from_utf8_lossy(bytes_until_nul(&bytes)).into_owned())
    }
}

/// Decoding through WIC, for the clipboard's images and image files.
struct WicDecoder;

impl ImageDecoder for WicDecoder {
    fn decode(&self, encoded: &[u8]) -> Option<DecodedImage> {
        let factory = gfx::wic().ok()?;
        // SAFETY: the stream reads from `encoded`, which outlives every use below; the
        // pixels are copied into a buffer of the frame's size.
        unsafe {
            let stream = factory.CreateStream().ok()?;
            stream.InitializeFromMemory(encoded).ok()?;
            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let format = frame.GetPixelFormat().ok()?;
            let has_alpha = factory
                .CreateComponentInfo(&format)
                .and_then(|info| info.cast::<IWICPixelFormatInfo2>())
                .and_then(|info| info.SupportsTransparency())
                .is_ok_and(|t| t.as_bool());
            let converter = factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (mut width, mut height) = (0u32, 0u32);
            converter.GetSize(&mut width, &mut height).ok()?;
            let mut straight_bgra = vec![0u8; width as usize * height as usize * 4];
            converter
                .CopyPixels(std::ptr::null(), width * 4, &mut straight_bgra)
                .ok()?;
            Some(DecodedImage {
                width,
                height,
                straight_bgra,
                has_alpha,
            })
        }
    }

    fn load_file(&self, path: &str) -> Option<Arc<BgraImage>> {
        gfx::load_image_file(Path::new(path)).ok().map(Arc::new)
    }
}

/// What the clipboard holds for pasting into a capture: an image (a sticker) or text.
pub enum ClipContent {
    Image(BgraImage),
    Text(String),
}

/// Read the clipboard for a capture's paste: an image, else its text (a colour value is
/// just text here). `_owner` is kept for symmetry with the setters.
pub fn read(_owner: Option<HWND>) -> Option<ClipContent> {
    match read_pin(|_| None)? {
        ClipboardPin::Image(img) => Some(ClipContent::Image((*img).clone())),
        ClipboardPin::Text(text) | ClipboardPin::Color { text, .. } => {
            Some(ClipContent::Text(text))
        }
    }
}

/// What the clipboard holds as a pin (`clipboard_pin_source::resolve`), or `None`: nothing
/// a pin can show, or the clipboard stayed locked. `parse_color` reads a colour value.
pub fn read_pin(parse_color: impl Fn(&str) -> Option<Color>) -> Option<ClipboardPin> {
    let reader = ClipboardReader {
        _open: Open::new(None)?,
    };
    clipboard_pin_source::resolve(&reader, &WicDecoder, parse_color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_drop_lists_wide_paths_after_its_header() {
        let bytes = hdrop_bytes(&[Path::new("C:\\a.png"), Path::new("b")]);

        assert_eq!(&bytes[..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1i32.to_le_bytes());
        let list = &bytes[20..];
        let units: Vec<u16> = list
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let expected: Vec<u16> = "C:\\a.png\0b\0\0".encode_utf16().collect();
        assert_eq!(units, expected);
    }

    #[test]
    fn standard_formats_go_by_wpf_names_both_ways() {
        for (id, name) in [
            (2, "Bitmap"),
            (8, "DeviceIndependentBitmap"),
            (13, "UnicodeText"),
            (15, "FileDrop"),
            (17, "Format17"),
        ] {
            assert_eq!(standard_format_name(id), Some(name));
            assert_eq!(standard_format_id(&name.to_lowercase()), Some(id));
        }
        assert_eq!(standard_format_name(3), None);
        assert_eq!(standard_format_id("PNG"), None);
    }

    #[test]
    fn clipboard_text_stops_at_its_terminator() {
        let bytes: Vec<u8> = "hi\0junk"
            .encode_utf16()
            .flat_map(|c| c.to_le_bytes())
            .collect();

        assert_eq!(utf16_until_nul(&bytes), "hi");
        assert_eq!(bytes_until_nul(b"html\0\0"), b"html");
    }

    #[test]
    fn the_picker_formats_match_the_windows_ids() {
        use windows::Win32::System::Ole::{CF_DIBV5, CF_OEMTEXT};
        assert_eq!(
            standard_format_name(u32::from(CF_DIBV5.0)),
            Some("Format17")
        );
        assert_eq!(
            standard_format_name(u32::from(CF_OEMTEXT.0)),
            Some("OEMText")
        );
        assert_eq!(standard_format_id("FileDrop"), Some(u32::from(CF_HDROP.0)));
    }
}
