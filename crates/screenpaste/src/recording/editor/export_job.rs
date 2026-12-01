//! Exporting the trimmed clip (C# `Export` and `RenderAnnotationOverlay`): the annotations
//! rendered to a transparent PNG at the clip's size for ffmpeg to burn in, the blur regions
//! as ffmpeg filters, and ffmpeg run on a worker thread that reports its progress and its
//! outcome to the editor window with a posted message.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use screenpaste_core::editor::annotation::Annotation;
use screenpaste_core::geom::Matrix;
use screenpaste_core::image::BgraImage;
use screenpaste_core::recording::export::{BlurRegion, ExportRequest};
use screenpaste_core::recording::format::RecordingFormat;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::super::export::{self, ExportError};
use crate::gfx::annotations::{AnnotationCache, Scene};
use crate::gfx::paint::Painter;
use crate::gfx::{bitmap_of, d2d, encode_png, wic};
use crate::win::paths;

/// Progress is kept in thousandths.
const PROGRESS_SCALE: f64 = 1000.0;

/// `annotations` drawn through `transform` onto a transparent `width` × `height` image, off
/// screen, by the same renderer the preview uses (blur regions are not drawn: ffmpeg does
/// those).
pub(super) fn render_layer(
    annotations: &[Annotation],
    width: u32,
    height: u32,
    transform: &Matrix,
) -> windows::core::Result<BgraImage> {
    let (w, h) = (width.max(1), height.max(1));
    // SAFETY: a WIC-backed render target drawn once and read back; every object lives in
    // this function.
    unsafe {
        let bitmap =
            wic()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = d2d()?.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        let painter = Painter::new(&target)?;
        // Only blur and magnifier annotations read the scene; neither is drawn here.
        let blank = BgraImage::new(1, 1);
        let blank_bitmap = bitmap_of(&target, &blank)?;
        let scene = Scene::bare(&blank, &blank_bitmap);

        target.BeginDraw();
        painter.clear(screenpaste_core::color::Color::TRANSPARENT);
        painter.set_transform(transform);
        let mut cache = AnnotationCache::default();
        for a in annotations {
            cache.draw(&painter, &scene, a);
        }
        target.EndDraw(None, None)?;

        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)
    }
}

/// The annotations as a transparent PNG the clip's size in the temp folder, for ffmpeg to
/// overlay; `None` when there are none to draw.
pub(super) fn write_overlay(
    annotations: &[Annotation],
    width: u32,
    height: u32,
) -> Result<Option<PathBuf>, String> {
    if annotations.is_empty() {
        return Ok(None);
    }
    let image =
        render_layer(annotations, width, height, &Matrix::default()).map_err(|e| e.message())?;
    let png = encode_png(&image).map_err(|e| e.message())?;
    let dir = paths::temp_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = dir.join(format!("ov_{}_{nanos}.png", std::process::id()));
    std::fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(Some(path))
}

/// Everything one export needs.
pub(super) struct ExportSpec {
    pub ffmpeg: PathBuf,
    pub input: PathBuf,
    pub output: PathBuf,
    pub format: RecordingFormat,
    pub fps: u32,
    pub start: f64,
    /// `None` exports to the end of the clip.
    pub duration: Option<f64>,
    /// The annotation overlay PNG, deleted when the export ends.
    pub overlay: Option<PathBuf>,
    pub blurs: Vec<BlurRegion>,
}

/// What the worker shares with the window.
#[derive(Default)]
struct Shared {
    progress: AtomicU32,
    result: Mutex<Option<Result<(), ExportError>>>,
}

/// A running export.
pub(super) struct ExportJob {
    pub output: PathBuf,
    /// Put the saved file on the clipboard (the copy gesture).
    pub copy: bool,
    cancel: Arc<AtomicBool>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl ExportJob {
    /// Start exporting on a worker thread; progress and the outcome are announced to `window`
    /// with `message`.
    pub fn start(
        window: HWND,
        message: u32,
        spec: ExportSpec,
        copy: bool,
    ) -> Result<ExportJob, String> {
        let cancel = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared::default());
        let output = spec.output.clone();
        let window = window.0 as isize;
        let thread = {
            let cancel = Arc::clone(&cancel);
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("ScreenPaste recording export".to_owned())
                .spawn(move || work(&spec, &cancel, &shared, window, message))
                .map_err(|e| e.to_string())?
        };
        Ok(ExportJob {
            output,
            copy,
            cancel,
            shared,
            thread: Some(thread),
        })
    }

    /// How far along it is, in `[0, 1]`.
    pub fn progress(&self) -> f64 {
        self.shared.progress.load(Ordering::Acquire) as f64 / PROGRESS_SCALE
    }

    /// The outcome, once the worker is done.
    pub fn take_result(&self) -> Option<Result<(), ExportError>> {
        self.shared
            .result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Cancel it and hand back the worker to join (the window is closing).
    pub fn abandon(mut self) -> Option<JoinHandle<()>> {
        self.cancel();
        self.thread.take()
    }
}

fn notify(window: isize, message: u32) {
    // SAFETY: PostMessageW may be called from any thread; a destroyed window only makes it
    // fail.
    unsafe {
        let _ = PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0));
    }
}

/// The worker: run ffmpeg, report, clean up the overlay.
fn work(spec: &ExportSpec, cancel: &AtomicBool, shared: &Shared, window: isize, message: u32) {
    let input = spec.input.to_string_lossy().into_owned();
    let output = spec.output.to_string_lossy().into_owned();
    let overlay = spec
        .overlay
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let request = ExportRequest {
        input: &input,
        output: &output,
        format: spec.format,
        start_seconds: spec.start,
        duration_seconds: spec.duration,
        fps: spec.fps,
        overlay_png: overlay.as_deref(),
        blur_regions: &spec.blurs,
    };
    let mut last = u32::MAX;
    let result = export::run(&spec.ffmpeg, &request, cancel, |p| {
        let permille = (p.clamp(0.0, 1.0) * PROGRESS_SCALE) as u32;
        if permille != last {
            last = permille;
            shared.progress.store(permille, Ordering::Release);
            notify(window, message);
        }
    });
    if let Some(png) = &spec.overlay {
        let _ = std::fs::remove_file(png);
    }
    *shared.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
    notify(window, message);
}
