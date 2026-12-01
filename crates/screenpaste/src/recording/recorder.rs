//! One recording (C# `ScreenRecorder`): ffmpeg, the capture thread and the audio, started
//! together, and stopped in the order that lets ffmpeg finish the file.

use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use screenpaste_core::geom::PixelRect;
use screenpaste_core::recording::ffmpeg_args::VideoInput;
use screenpaste_core::recording::format::{AudioSource, RecordingFormat, container_carries_audio};
use screenpaste_core::recording::region::pack_origin;
use screenpaste_core::recording::timing::{clamp_fps, even_frame_size};

use super::audio::AudioCapture;
use super::capture::{self, CaptureJob};
use super::ffmpeg::{self, Encoder};

/// How long a stopping capture thread may take before ffmpeg is presumed stuck and killed
/// (C# `Join(3000)`).
const CAPTURE_STOP_TIMEOUT: Duration = Duration::from_secs(3);
/// The same for the audio pump (C# `Join(1000)`).
const AUDIO_STOP_TIMEOUT: Duration = Duration::from_secs(1);
const STOP_POLL: Duration = Duration::from_millis(10);

/// Why a recording could not start.
#[derive(Debug)]
pub(super) enum StartError {
    /// No bundled or system ffmpeg.
    NoFfmpeg,
    Failed(String),
}

/// What to record.
pub(super) struct RecorderConfig {
    /// Screen pixels.
    pub region: PixelRect,
    pub fps: i32,
    /// `None` records the near-lossless intermediate MP4 for the editor.
    pub format: Option<RecordingFormat>,
    pub output: PathBuf,
    pub capture_cursor: bool,
    pub audio: AudioSource,
}

/// A running recording.
pub(super) struct Recorder {
    encoder: Option<Encoder>,
    audio: Option<AudioCapture>,
    capture: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    video_faulted: Arc<AtomicBool>,
    origin: Arc<AtomicU64>,
    region: PixelRect,
    fps: u32,
    format: Option<RecordingFormat>,
    output: PathBuf,
    ffmpeg: PathBuf,
    audio_degraded: bool,
}

/// Connect the inputs of a started `encoder`: the audio pump to its pipe, then a capture
/// thread (its job built by `job` around ffmpeg's stdin).
fn feed(
    encoder: &mut Encoder,
    audio: Option<&mut AudioCapture>,
    job: impl FnOnce(ChildStdin) -> CaptureJob,
) -> Result<JoinHandle<()>, String> {
    if let (Some(audio), Some(pipe)) = (audio, encoder.audio_pipe()) {
        audio
            .start_pump(Box::new(move |pcm| pipe.write(pcm)))
            .map_err(|e| e.to_string())?;
    }
    let stdin = encoder
        .take_video_input()
        .ok_or_else(|| "ffmpeg has no stdin".to_owned())?;
    capture::spawn(job(stdin)).map_err(|e| e.to_string())
}

/// Poll `done` until it holds or `timeout` passes; true when it held.
fn wait_until(timeout: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(STOP_POLL);
    }
    true
}

impl Recorder {
    /// Find ffmpeg, open the audio devices, start ffmpeg and begin capturing.
    pub(super) fn start(config: RecorderConfig) -> Result<Recorder, StartError> {
        let ffmpeg = ffmpeg::locate().ok_or(StartError::NoFfmpeg)?;
        let (width, height) = even_frame_size(config.region.width, config.region.height);
        let region = PixelRect::new(
            config.region.x,
            config.region.y,
            width as i32,
            height as i32,
        );
        let fps = clamp_fps(config.fps);

        // Audio only rides in a container that carries it (the intermediate or a direct
        // MP4); GIF/WebP never open a device.
        let wants_audio =
            config.audio != AudioSource::None && container_carries_audio(config.format);
        let mut audio = if wants_audio {
            AudioCapture::open(config.audio)
        } else {
            None
        };
        // Requested, but no usable device: record silently and say so.
        let audio_degraded = wants_audio && audio.is_none();

        let video = VideoInput { width, height, fps };
        let mut encoder = Encoder::spawn(
            &ffmpeg,
            &video,
            config.format,
            &config.output,
            audio.is_some(),
        )
        .map_err(|e| StartError::Failed(e.to_string()))?;

        let stop = Arc::new(AtomicBool::new(false));
        let video_faulted = Arc::new(AtomicBool::new(false));
        let origin = Arc::new(AtomicU64::new(pack_origin(region.x, region.y)));
        let fed = feed(&mut encoder, audio.as_mut(), |output| CaptureJob {
            width,
            height,
            fps,
            capture_cursor: config.capture_cursor,
            origin: Arc::clone(&origin),
            stop: Arc::clone(&stop),
            faulted: Arc::clone(&video_faulted),
            output,
        });
        let capture = match fed {
            Ok(capture) => capture,
            Err(e) => {
                // Half started: stop everything and leave no partial file behind.
                stop.store(true, Ordering::Release);
                drop(audio);
                encoder.kill();
                let _ = encoder.finish(true);
                let _ = std::fs::remove_file(&config.output);
                return Err(StartError::Failed(e));
            }
        };

        Ok(Recorder {
            encoder: Some(encoder),
            audio,
            capture: Some(capture),
            stop,
            video_faulted,
            origin,
            region,
            fps,
            format: config.format,
            output: config.output,
            ffmpeg,
            audio_degraded,
        })
    }

    /// The recorded rectangle (even-sized) at its starting position.
    pub(super) fn region(&self) -> PixelRect {
        self.region
    }

    /// The live origin the HUD moves when the frame is dragged.
    pub(super) fn origin(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.origin)
    }

    pub(super) fn fps(&self) -> u32 {
        self.fps
    }

    pub(super) fn format(&self) -> Option<RecordingFormat> {
        self.format
    }

    pub(super) fn output(&self) -> &Path {
        &self.output
    }

    pub(super) fn ffmpeg(&self) -> &Path {
        &self.ffmpeg
    }

    /// Audio was requested but no device could be captured.
    pub(super) fn audio_degraded(&self) -> bool {
        self.audio_degraded
    }

    /// Stop capturing and let ffmpeg finish the file. Blocks (a direct GIF can take a
    /// while to encode): call it on a worker thread.
    pub(super) fn finish(mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::Release);
        let mut encoder = self
            .encoder
            .take()
            .ok_or_else(|| "the recording has no encoder".to_owned())?;

        // Frames first, while the audio pump keeps ffmpeg's other input moving. A capture
        // thread that does not stop is blocked writing to an ffmpeg that stopped reading.
        if let Some(capture) = self.capture.take() {
            if !wait_until(CAPTURE_STOP_TIMEOUT, || capture.is_finished()) {
                encoder.kill();
            }
            let _ = capture.join();
        }
        // Then the audio, so nothing writes to the pipe once ffmpeg is told it ended.
        if let Some(audio) = self.audio.take() {
            audio.request_stop();
            if !wait_until(AUDIO_STOP_TIMEOUT, || audio.pump_finished()) {
                // Blocked on the pipe: killing ffmpeg fails the write and frees the pump.
                encoder.kill();
                wait_until(AUDIO_STOP_TIMEOUT, || audio.pump_finished());
            }
            drop(audio);
        }
        encoder.finish(self.video_faulted.load(Ordering::Acquire))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // Abandoned without finish (the app is exiting mid-recording): signal the threads
        // and let go without waiting. ffmpeg is not killed: as in the C# app, its inputs end
        // when the threads (or the process) do, and it finishes the file on its own.
        self.stop.store(true, Ordering::Release);
        if let Some(audio) = &self.audio {
            audio.request_stop();
        }
    }
}
