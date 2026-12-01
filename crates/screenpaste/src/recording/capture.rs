//! The capture thread (C# `ScreenRecorder.CaptureLoop` / `CaptureFrame` and `CursorCapture`):
//! grabs the region with GDI at the frame rate, draws the mouse pointer in (GDI leaves it
//! out), and writes each frame to ffmpeg's stdin.

use std::io::{self, Write};
use std::process::ChildStdin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use screenpaste_core::recording::region::unpack_origin;
use screenpaste_core::recording::timing::{Pacer, frame_interval};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HICON, ICONINFO,
};

/// Everything the capture thread needs.
pub(super) struct CaptureJob {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub capture_cursor: bool,
    /// The region's top-left (screen px, [`pack_origin`]ed); the HUD moves it mid-recording.
    ///
    /// [`pack_origin`]: screenpaste_core::recording::region::pack_origin
    pub origin: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    /// Set when a frame could not be written (ffmpeg went away).
    pub faulted: Arc<AtomicBool>,
    pub output: ChildStdin,
}

/// Start capturing on a new thread. The thread ends, closing ffmpeg's stdin, once `stop` is
/// set or ffmpeg stops reading.
pub(super) fn spawn(job: CaptureJob) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("ScreenPaste recorder".to_owned())
        .spawn(move || run(job))
}

fn run(mut job: CaptureJob) {
    let Some(mut grabber) = FrameGrabber::new(job.width, job.height) else {
        job.faulted.store(true, Ordering::Release);
        return;
    };
    let start = Instant::now();
    let mut pacer = Pacer::new(frame_interval(job.fps));
    while !job.stop.load(Ordering::Acquire) {
        // One read of the origin, so the frame and its pointer agree even mid-drag.
        let (x, y) = unpack_origin(job.origin.load(Ordering::Acquire));
        if job
            .output
            .write_all(grabber.grab(x, y, job.capture_cursor))
            .is_err()
        {
            job.faulted.store(true, Ordering::Release);
            break;
        }
        let wait = pacer.tick_done(start.elapsed());
        if !wait.is_zero() {
            thread::sleep(wait);
        }
    }
}

/// A top-down 32-bit DIB the screen is copied into, reused for every frame. Lives on the
/// capture thread only.
struct FrameGrabber {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *const u8,
    len: usize,
    width: i32,
    height: i32,
}

impl FrameGrabber {
    fn new(width: u32, height: u32) -> Option<FrameGrabber> {
        let (w, h) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down, as ffmpeg's rawvideo expects
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: standard GDI setup; every object created here is released in Drop, or
        // right here when a later step fails.
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return None;
            }
            let memory = CreateCompatibleDC(Some(screen));
            if memory.is_invalid() {
                ReleaseDC(None, screen);
                return None;
            }
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bitmap =
                match CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(b) if !bits.is_null() => b,
                    Ok(b) => {
                        let _ = DeleteObject(b.into());
                        let _ = DeleteDC(memory);
                        ReleaseDC(None, screen);
                        return None;
                    }
                    Err(_) => {
                        let _ = DeleteDC(memory);
                        ReleaseDC(None, screen);
                        return None;
                    }
                };
            let previous = SelectObject(memory, bitmap.into());
            Some(FrameGrabber {
                screen,
                memory,
                bitmap,
                previous,
                bits: bits as *const u8,
                len: width as usize * height as usize * 4,
                width: w,
                height: h,
            })
        }
    }

    /// The screen at (`x`, `y`) (screen px) as BGRX bytes, with the pointer when asked. On a
    /// failed copy (the secure desktop, a UAC prompt) the previous frame repeats, keeping
    /// the timeline intact.
    fn grab(&mut self, x: i32, y: i32, cursor: bool) -> &[u8] {
        // SAFETY: the DCs and the DIB live as long as `self`; GdiFlush completes the drawing
        // before the DIB's memory is read. The slice borrows `self` mutably, so it cannot
        // outlive the bitmap, and no second grab can redraw the memory while it is read.
        unsafe {
            let _ = BitBlt(
                self.memory,
                0,
                0,
                self.width,
                self.height,
                Some(self.screen),
                x,
                y,
                SRCCOPY,
            );
            if cursor {
                draw_cursor(self.memory, x, y);
            }
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.len)
        }
    }
}

impl Drop for FrameGrabber {
    fn drop(&mut self) {
        // SAFETY: releasing exactly what `new` created, in reverse order.
        unsafe {
            SelectObject(self.memory, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
            ReleaseDC(None, self.screen);
        }
    }
}

/// Draw the pointer into `dc`, whose origin is the screen point (`origin_x`, `origin_y`),
/// with its hotspot where the user sees the tip (C# `CursorSnapshot.Locate` +
/// `CursorCapture.Draw`). Nothing while the pointer is hidden.
fn draw_cursor(dc: HDC, origin_x: i32, origin_y: i32) {
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is sized for the call.
    if unsafe { GetCursorInfo(&mut info) }.is_err()
        || info.flags != CURSOR_SHOWING
        || info.hCursor.0.is_null()
    {
        return;
    }
    let icon = HICON(info.hCursor.0);
    let (hot_x, hot_y) = hotspot(icon);
    let x = info.ptScreenPos.x - hot_x - origin_x;
    let y = info.ptScreenPos.y - hot_y - origin_y;
    // SAFETY: drawing the system's current cursor into our own memory DC.
    unsafe {
        let _ = DrawIconEx(dc, x, y, icon, 0, 0, 0, None, DI_NORMAL);
    }
}

/// The cursor's hotspot; GetIconInfo's bitmap copies are freed straight away.
fn hotspot(icon: HICON) -> (i32, i32) {
    let mut info = ICONINFO::default();
    // SAFETY: `info` is a valid out pointer; the two bitmaps GetIconInfo creates are ours to
    // delete.
    unsafe {
        if GetIconInfo(icon, &mut info).is_err() {
            return (0, 0);
        }
        if !info.hbmMask.0.is_null() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        if !info.hbmColor.0.is_null() {
            let _ = DeleteObject(info.hbmColor.into());
        }
    }
    (info.xHotspot as i32, info.yHotspot as i32)
}
