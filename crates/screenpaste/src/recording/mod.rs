//! Region recording (C# `App.ToggleRecord` / `StartRecording` / `StopRecording` /
//! `OnDisplaySettingsChanged`, and `Recording/*`): pick a region, record it with ffmpeg
//! while a HUD shows the elapsed time, then trim, annotate and export it in the
//! post-recording editor (or, with "skip editor", save it straight away).
//!
//! # Threads and how results reach the UI
//!
//! The flow itself runs on the UI thread, driven by [`RecordingCommand`]s that windows post
//! to the app (`AppCommand::Recording`), so it never runs inside another window's handler.
//! Frame capture, audio capture and mixing, and waiting for ffmpeg run on threads of their
//! own. A worker cannot use `app::post` (its queue is thread-local to the UI thread), so it
//! calls [`post_from_worker`]: the command goes onto [`WORKER_EVENTS`], a mutex-guarded
//! queue, and `app::WM_APP_RECORDING` is posted to the main window, whose handle the worker
//! was given when it was spawned. Every round of the app's command loop (which that message
//! triggers) calls [`deliver_worker_events`], moving the queued commands into the app's own
//! queue; from there they run like any other posted command. Checking on every round, not
//! only on the wake-up, means a wake-up swallowed by a modal loop (the tray menu) delays a
//! result but never loses it. `PostMessageW` is thread-safe; if the main window is gone (the
//! app is exiting) the wake-up simply fails.

mod audio;
mod capture;
mod editor;
mod export;
mod ffmpeg;
mod hud;
mod pipe;
mod recorder;
mod selector;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use screenpaste_core::geom::PixelRect;
use screenpaste_core::recording::export::ExportRequest;
use screenpaste_core::recording::format::{AudioSource, RecordingFormat};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::app::{self, AppCommand};
use crate::win::paths;
use crate::win::tray::BalloonIcon;
use editor::{EditorClip, EditorRequest};
use hud::Hud;
use recorder::{Recorder, RecorderConfig, StartError};

/// Work for the recording flow, run on the UI thread.
pub enum RecordingCommand {
    /// The record hotkey or tray item: start (open the region selector) or stop.
    Toggle,
    /// The selector closed with a region (screen px), or `None` when cancelled.
    RegionChosen(Option<PixelRect>),
    /// The HUD's Stop button.
    Stop,
    /// The display configuration changed (`WM_DISPLAYCHANGE`).
    DisplayChanged,
    /// A worker stopped the recorder: the recorded clip, or the error to log.
    Recorded(Result<Clip, String>),
    /// A worker saved the final file, or failed to.
    Saved(Result<PathBuf, String>),
    /// The post-recording editor `window` needs a dialog (run here, outside its handler).
    Editor {
        window: isize,
        request: EditorRequest,
    },
}

/// A finished recording on disk.
pub struct Clip {
    path: PathBuf,
    /// `None`: the editor's intermediate MP4, still to be turned into the final file.
    format: Option<RecordingFormat>,
    fps: u32,
    ffmpeg: PathBuf,
    /// The recorded frame's size in px.
    width: u32,
    height: u32,
}

/// Where the flow is.
enum Phase {
    Idle,
    Selecting(HWND),
    Recording {
        recorder: Box<Recorder>,
        hud: Option<Hud>,
    },
}

thread_local! {
    static PHASE: RefCell<Phase> = const { RefCell::new(Phase::Idle) };
}

/// Commands from worker threads, waiting for [`deliver_worker_events`].
static WORKER_EVENTS: Mutex<Vec<RecordingCommand>> = Mutex::new(Vec::new());

/// Start or stop a recording (the record hotkey and the tray item). Only posts, so it is
/// safe from any window handler on the UI thread.
pub fn toggle() {
    app::post(AppCommand::Recording(RecordingCommand::Toggle));
}

/// Close every post-recording editor, deleting their intermediates (the app is exiting).
pub fn close_all() {
    editor::close_all();
}

/// True while a recording runs (for the tray menu's label).
pub fn is_recording() -> bool {
    PHASE.with(|p| {
        p.try_borrow()
            .is_ok_and(|p| matches!(*p, Phase::Recording { .. }))
    })
}

/// Move the commands queued by worker threads into the app's queue (the app's answer to
/// `WM_APP_RECORDING`).
pub fn deliver_worker_events() {
    let events = std::mem::take(&mut *WORKER_EVENTS.lock().unwrap_or_else(PoisonError::into_inner));
    for event in events {
        app::post(AppCommand::Recording(event));
    }
}

/// Queue `cmd` for the UI thread from a worker and wake the main window `main`.
fn post_from_worker(main: isize, cmd: RecordingCommand) {
    WORKER_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(cmd);
    // SAFETY: PostMessageW may be called from any thread; a stale or destroyed handle only
    // makes it fail.
    unsafe {
        let _ = PostMessageW(
            Some(HWND(main as *mut _)),
            app::WM_APP_RECORDING,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

/// Run `job` on a worker thread and send its result to the UI thread.
fn spawn_worker(name: &str, job: impl FnOnce() -> RecordingCommand + Send + 'static) {
    let main = app::main_hwnd().0 as isize;
    let spawned = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || post_from_worker(main, job()));
    if let Err(e) = spawned {
        failed(&e.to_string());
    }
}

fn balloon(text: String, icon: BalloonIcon) {
    app::post(AppCommand::Balloon { text, icon });
}

fn failed(reason: &str) {
    balloon(loc::tf("rec.failed", &[&reason]), BalloonIcon::Error);
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// What the flow is doing, without borrowing its state.
enum Now {
    Idle,
    Selecting(HWND),
    Recording,
}

fn now() -> Now {
    PHASE.with(|p| match &*p.borrow() {
        Phase::Idle => Now::Idle,
        Phase::Selecting(hwnd) => Now::Selecting(*hwnd),
        Phase::Recording { .. } => Now::Recording,
    })
}

fn set_phase(phase: Phase) {
    PHASE.with(|p| *p.borrow_mut() = phase);
}

/// Run one command (from `AppCommand::Recording`). The state is never borrowed while a
/// window is created or destroyed.
pub fn run(cmd: RecordingCommand) {
    match cmd {
        RecordingCommand::Toggle => match now() {
            Now::Idle => open_selector(),
            Now::Selecting(hwnd) => selector::activate(hwnd),
            Now::Recording => stop(),
        },
        RecordingCommand::RegionChosen(region) => {
            if matches!(now(), Now::Selecting(_)) {
                set_phase(Phase::Idle);
                if let Some(region) = region {
                    start(region);
                }
            }
        }
        RecordingCommand::Stop => stop(),
        RecordingCommand::DisplayChanged => match now() {
            // The frozen backdrop no longer matches the screen: cancel.
            Now::Selecting(hwnd) => selector::cancel(hwnd),
            // The fixed capture rect and HUD would drift off the resized desktop, and the
            // stream size cannot change: stop and keep what was captured.
            Now::Recording => {
                balloon(loc::t("rec.displayChanged"), BalloonIcon::Warning);
                stop();
            }
            Now::Idle => {}
        },
        RecordingCommand::Recorded(result) => recorded(result),
        RecordingCommand::Saved(Ok(path)) => balloon(
            loc::tf("rec.saved", &[&file_name(&path)]),
            BalloonIcon::Info,
        ),
        RecordingCommand::Saved(Err(e)) => {
            app::log_error(&format!("saving the recording failed: {e}"));
            failed("ffmpeg");
        }
        RecordingCommand::Editor { window, request } => editor::run_request(window, request),
    }
}

fn open_selector() {
    match selector::open() {
        Ok(hwnd) => set_phase(Phase::Selecting(hwnd)),
        Err(e) => failed(&e),
    }
}

/// `ScreenPaste_<stamp><ext>` in the save folder.
fn save_path(save_dir: &str, format: RecordingFormat) -> PathBuf {
    PathBuf::from(save_dir).join(format!(
        "ScreenPaste_{}{}",
        app::file_stamp(),
        format.extension()
    ))
}

/// A fresh `%TEMP%\ScreenPaste\rec_<unique>.mp4` for the intermediate clip.
fn intermediate_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    paths::temp_dir().join(format!("rec_{}_{nanos}.mp4", std::process::id()))
}

fn start(region: PixelRect) {
    let s = app::settings();
    // Default flow: a near-lossless intermediate for the post-recording editor. "Skip
    // editor" keeps the original record-straight-to-file behaviour.
    let (format, output) = if s.record_skip_editor {
        let format = RecordingFormat::parse(&s.record_format);
        (Some(format), save_path(&s.save_directory, format))
    } else {
        (None, intermediate_path())
    };
    if let Some(dir) = output.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            failed(&e.to_string());
            return;
        }
    }

    let config = RecorderConfig {
        region,
        fps: s.record_fps,
        format,
        output,
        capture_cursor: s.record_capture_cursor,
        audio: AudioSource::parse(&s.record_audio_source),
    };
    let recorder = match Recorder::start(config) {
        Ok(r) => r,
        Err(StartError::NoFfmpeg) => {
            balloon(loc::t("rec.noFfmpeg"), BalloonIcon::Error);
            return;
        }
        Err(StartError::Failed(e)) => {
            failed(&e);
            return;
        }
    };
    // Audio was asked for but no device works (common over RDP): record silently, and say so.
    if recorder.audio_degraded() {
        balloon(loc::t("rec.audioUnavailable"), BalloonIcon::Warning);
    }
    // Without a HUD the recording still runs; the tray item and the hotkey stop it.
    let hud = match hud::open(recorder.region(), recorder.origin()) {
        Ok(hud) => Some(hud),
        Err(e) => {
            app::log_error(&format!("recording HUD failed: {e}"));
            None
        }
    };
    set_phase(Phase::Recording {
        recorder: Box::new(recorder),
        hud,
    });
}

fn stop() {
    let phase = PHASE.with(|p| {
        let mut p = p.borrow_mut();
        match *p {
            Phase::Recording { .. } => std::mem::replace(&mut *p, Phase::Idle),
            _ => Phase::Idle,
        }
    });
    let Phase::Recording { recorder, hud } = phase else {
        return;
    };
    if let Some(hud) = hud {
        hud.close();
    }
    // A direct save encodes the final file while flushing, which can take a moment; the
    // intermediate flushes almost at once.
    if recorder.format().is_some() {
        balloon(loc::t("rec.encoding"), BalloonIcon::Info);
    }
    spawn_worker("ScreenPaste recording finisher", move || {
        let region = recorder.region();
        let clip = Clip {
            path: recorder.output().to_path_buf(),
            format: recorder.format(),
            fps: recorder.fps(),
            ffmpeg: recorder.ffmpeg().to_path_buf(),
            width: region.width.max(0) as u32,
            height: region.height.max(0) as u32,
        };
        let result = recorder.finish();
        if result.is_err() && clip.format.is_none() {
            let _ = std::fs::remove_file(&clip.path);
        }
        RecordingCommand::Recorded(result.map(|()| clip))
    });
}

fn recorded(result: Result<Clip, String>) {
    let clip = match result {
        Ok(clip) => clip,
        Err(e) => {
            app::log_error(&format!("recording failed: {e}"));
            failed("ffmpeg");
            return;
        }
    };
    if clip.format.is_some() {
        balloon(
            loc::tf("rec.saved", &[&file_name(&clip.path)]),
            BalloonIcon::Info,
        );
        return;
    }
    hand_off_to_editor(clip);
}

/// The intermediate clip is ready: open the post-recording editor on it (C#
/// `RecordingEditorWindow`), which exports and reports `rec.saved` itself and deletes the
/// intermediate when it closes.
fn hand_off_to_editor(clip: Clip) {
    let opened = editor::open(EditorClip {
        path: clip.path.clone(),
        ffmpeg: clip.ffmpeg.clone(),
        fps: clip.fps,
        width: clip.width,
        height: clip.height,
    });
    if let Err(e) = opened {
        app::log_error(&format!("the recording editor failed to open: {e}"));
        export_whole(clip);
    }
}

/// Without the editor, do what the "skip editor" setting would have produced: the whole
/// clip in the chosen format in the save folder. The intermediate is deleted once that file
/// is written; when it cannot be, the intermediate is kept (it is the only copy) and its
/// path logged.
fn export_whole(clip: Clip) {
    let s = app::settings();
    let format = RecordingFormat::parse(&s.record_format);
    let output = save_path(&s.save_directory, format);
    if let Err(e) = std::fs::create_dir_all(&s.save_directory) {
        app::log_error(&format!(
            "saving the recording failed ({e}); it is kept at {}",
            clip.path.display()
        ));
        failed(&e.to_string());
        return;
    }
    balloon(loc::t("rec.encoding"), BalloonIcon::Info);
    spawn_worker("ScreenPaste recording export", move || {
        let input = clip.path.to_string_lossy().into_owned();
        let output_text = output.to_string_lossy().into_owned();
        let request = ExportRequest {
            input: &input,
            output: &output_text,
            format,
            start_seconds: 0.0,
            duration_seconds: None,
            fps: clip.fps,
            overlay_png: None,
            blur_regions: &[],
        };
        let never = std::sync::atomic::AtomicBool::new(false);
        let result = match export::run(&clip.ffmpeg, &request, &never, |_| {}) {
            Ok(()) => {
                let _ = std::fs::remove_file(&clip.path);
                Ok(output)
            }
            Err(e) => Err(format!(
                "{e}\nThe recording is kept at {}",
                clip.path.display()
            )),
        };
        RecordingCommand::Saved(result)
    });
}
