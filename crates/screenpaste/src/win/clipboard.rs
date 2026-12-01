//! The Windows clipboard: images (as a DIB plus PNG, so both old apps and browsers can paste
//! them), text, and reading an image back for pasting as a pin.

use screenpaste_core::image::BgraImage;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::core::w;

use crate::gfx;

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
    // SAFETY: the allocation is sized for `bytes` and unlocked before handing it over.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Some(h)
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
    let Some(_open) = Open::new(owner) else {
        return false;
    };
    // SAFETY: the clipboard is open; ownership of each HGLOBAL passes to the system.
    unsafe {
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Some(h) = global_from(&dib) {
            ok |= SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(h.0))).is_ok();
        }
        if let Some(h) = png.as_deref().and_then(global_from) {
            ok |= SetClipboardData(png_format(), Some(HANDLE(h.0))).is_ok();
        }
        ok
    }
}

/// Put text on the clipboard.
pub fn set_text(owner: Option<HWND>, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: reinterpreting the u16 buffer as bytes for the copy.
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let Some(_open) = Open::new(owner) else {
        return false;
    };
    // SAFETY: the clipboard is open; ownership of the HGLOBAL passes to the system.
    unsafe {
        let _ = EmptyClipboard();
        global_from(bytes)
            .is_some_and(|h| SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))).is_ok())
    }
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
        if p.is_null() || size == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(bytes)
    }
}

/// What the clipboard holds that a pin can show.
pub enum ClipContent {
    Image(BgraImage),
    Text(String),
}

/// Read an image (PNG preferred: it keeps transparency), else text.
pub fn read(owner: Option<HWND>) -> Option<ClipContent> {
    let _open = Open::new(owner)?;
    // SAFETY: the clipboard is open for the duration of these reads.
    unsafe {
        let png = png_format();
        if IsClipboardFormatAvailable(png).is_ok() {
            if let Some(img) = GetClipboardData(png)
                .ok()
                .and_then(read_global)
                .and_then(|b| gfx::decode_image(&b).ok())
            {
                return Some(ClipContent::Image(img));
            }
        }
        if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            if let Some(img) = GetClipboardData(CF_DIB.0 as u32)
                .ok()
                .and_then(read_global)
                .and_then(|b| decode_dib(&b))
            {
                return Some(ClipContent::Image(img));
            }
        }
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            if let Some(bytes) = GetClipboardData(CF_UNICODETEXT.0 as u32)
                .ok()
                .and_then(read_global)
            {
                let wide: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
                let text = String::from_utf16_lossy(&wide[..end]);
                if !text.trim().is_empty() {
                    return Some(ClipContent::Text(text));
                }
            }
        }
    }
    None
}

/// A CF_DIB (BITMAPINFOHEADER + optional masks + pixels) as an opaque image; 24 and 32 bpp.
fn decode_dib(bytes: &[u8]) -> Option<BgraImage> {
    if bytes.len() < 40 {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap_or_default());
    let i32_at = |i: usize| u32_at(i) as i32;
    let header = u32_at(0) as usize;
    let width = i32_at(4);
    let height = i32_at(8);
    let bpp = u16::from_le_bytes([bytes[14], bytes[15]]);
    let compression = u32_at(16);
    if width <= 0 || height == 0 || !(bpp == 24 || bpp == 32) {
        return None;
    }
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    }; // BI_BITFIELDS
    let offset = header + masks;
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let src_stride = (w * bpp as usize / 8 + 3) & !3;
    if bytes.len() < offset + src_stride * h {
        return None;
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_row = if height > 0 { h - 1 - y } else { y };
        let src = &bytes[offset + src_row * src_stride..];
        for x in 0..w {
            let (b, g, r) = match bpp {
                32 => (src[x * 4], src[x * 4 + 1], src[x * 4 + 2]),
                _ => (src[x * 3], src[x * 3 + 1], src[x * 3 + 2]),
            };
            let o = (y * w + x) * 4;
            out[o..o + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    BgraImage::from_pixels(w as u32, h as u32, out)
}
