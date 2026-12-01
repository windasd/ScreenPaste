//! The mouse pointer as it looked when a capture began (C# `Native/CursorSnapshot.cs`): a GDI
//! screen copy leaves it out, so ` / ! can show it in the snip. Its image is drawn once on
//! black and once on white, and the alpha a GDI draw loses comes back from the difference
//! ([`CursorSnapshot::from_renders`]). Taken before the overlay exists, whose own cursor would
//! otherwise be the one captured.

use screenpaste_core::rendering::cursor_alpha::{CursorSnapshot, placement};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetObjectW, HBITMAP, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HCURSOR, HICON,
    ICONINFO,
};

/// The pointer now, or `None` when it is hidden (touch input, an app hiding it) or could not
/// be drawn: the snip then simply has no pointer to show.
pub fn capture() -> Option<CursorSnapshot> {
    let (cursor, left, top, width, height) = locate()?;
    let on_black = render(cursor, width, height, 0x00)?;
    let on_white = render(cursor, width, height, 0xFF)?;
    CursorSnapshot::from_renders(width as u32, height as u32, &on_black, &on_white, left, top)
}

/// The pointer as the screen shows it: its handle, its image's top-left (hotspot applied)
/// and size in physical screen px. `None` while it is hidden.
fn locate() -> Option<(HCURSOR, i32, i32, i32, i32)> {
    let mut ci = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: ci is sized; the icon bitmaps GetIconInfo hands over are deleted below.
    unsafe {
        GetCursorInfo(&mut ci).ok()?;
        if ci.flags != CURSOR_SHOWING || ci.hCursor.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        GetIconInfo(HICON(ci.hCursor.0), &mut ii).ok()?;
        let size = image_size(&ii);
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        let (width, height) = size?;
        let (left, top) = placement::top_left(
            ci.ptScreenPos.x,
            ci.ptScreenPos.y,
            ii.xHotspot as i32,
            ii.yHotspot as i32,
        );
        Some((ci.hCursor, left, top, width, height))
    }
}

/// A colour cursor is as big as its colour bitmap; a monochrome one keeps its AND and XOR
/// masks stacked in one bitmap of twice its height.
fn image_size(ii: &ICONINFO) -> Option<(i32, i32)> {
    let bitmap_size = |h: HBITMAP| {
        let mut bm = BITMAP::default();
        // SAFETY: bm is a BITMAP-sized out buffer for a live bitmap handle.
        let n = unsafe {
            GetObjectW(
                HGDIOBJ(h.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as _),
            )
        };
        (n != 0).then_some((bm.bmWidth, bm.bmHeight))
    };
    let size = if !ii.hbmColor.is_invalid() {
        bitmap_size(ii.hbmColor)
    } else if !ii.hbmMask.is_invalid() {
        bitmap_size(ii.hbmMask).map(|(w, h)| (w, h / 2))
    } else {
        None
    };
    size.filter(|&(w, h)| w > 0 && h > 0)
}

/// The cursor drawn over a background of grey level `background`, as top-down BGRA bytes.
fn render(cursor: HCURSOR, width: i32, height: i32, background: u8) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let len = width as usize * height as usize * 4;
    // SAFETY: a memory DC with a DIB section of exactly `len` bytes; every GDI object is
    // selected out and deleted, and the bits are read while the bitmap is alive.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let result = dib.and_then(|dib| {
            if bits.is_null() {
                let _ = DeleteObject(dib.into());
                return None;
            }
            let old = SelectObject(dc, dib.into());
            std::ptr::write_bytes(bits as *mut u8, background, len);
            let drawn = DrawIconEx(dc, 0, 0, HICON(cursor.0), 0, 0, 0, None, DI_NORMAL).is_ok();
            let pixels = drawn.then(|| std::slice::from_raw_parts(bits as *const u8, len).to_vec());
            SelectObject(dc, old);
            let _ = DeleteObject(dib.into());
            pixels
        });
        let _ = DeleteDC(dc);
        result
    }
}
