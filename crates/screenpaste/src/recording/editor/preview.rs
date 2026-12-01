//! Playing the intermediate clip in the editor (the C# editor's `MediaElement`): a decoder
//! thread runs ffmpeg for one frame (scrubbing) or a paced run of frames (playback), each
//! frame raw BGRA at the preview's size, and hands the latest one to the editor window.
//!
//! The thread owns every ffmpeg it starts and kills it as soon as a newer command arrives,
//! so the UI thread never waits on ffmpeg. Results go into a shared [`Inbox`] (only the
//! newest frame is kept: a slow UI drops frames rather than queueing them) and a
//! `WM_APP_PREVIEW` message posted to the editor window says to look.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use screenpaste_core::image::BgraImage;
use screenpaste_core::recording::preview::{
    FrameSize, frame_args, frame_time, parse_duration, playback_args, probe_args,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::super::ffmpeg::{StderrTail, command};

/// A decoded frame and when in the clip it shows.
pub(super) struct Frame {
    pub time: f64,
    pub image: BgraImage,
}

/// What the decoder thread has for the window.
#[derive(Default)]
pub(super) struct Inbox {
    /// Set once: the clip's length (`None` when ffmpeg could not tell).
    pub opened: Option<Option<f64>>,
    /// The newest frame not yet shown.
    pub frame: Option<Frame>,
    /// A playback run reached the end of the clip and stopped (no loop span left).
    pub stopped: bool,
}

enum Command {
    /// Show the frame at this time.
    Show(f64),
    /// Play from `from` to `end`, then loop from `start` to `end`.
    Play {
        from: f64,
        start: f64,
        end: f64,
    },
    Pause,
    Quit,
}

/// The editor's handle on its decoder thread.
pub(super) struct Player {
    tx: Sender<Command>,
    inbox: Arc<Mutex<Inbox>>,
    thread: Option<JoinHandle<()>>,
}

/// What the thread needs to decode and to report.
struct Source {
    ffmpeg: PathBuf,
    input: String,
    fps: u32,
    size: FrameSize,
    window: isize,
    message: u32,
    inbox: Arc<Mutex<Inbox>>,
}

impl Player {
    /// Start the thread: it reads the clip's length first, then waits for commands. Its
    /// results are announced to `window` with `message`.
    pub fn start(
        window: HWND,
        message: u32,
        ffmpeg: PathBuf,
        input: PathBuf,
        fps: u32,
        size: FrameSize,
    ) -> Result<Player, String> {
        let (tx, rx) = mpsc::channel();
        let inbox = Arc::new(Mutex::new(Inbox::default()));
        let source = Source {
            ffmpeg,
            input: input.to_string_lossy().into_owned(),
            fps: fps.max(1),
            size,
            window: window.0 as isize,
            message,
            inbox: Arc::clone(&inbox),
        };
        let thread = thread::Builder::new()
            .name("ScreenPaste editor preview".to_owned())
            .spawn(move || run(&source, &rx))
            .map_err(|e| e.to_string())?;
        Ok(Player {
            tx,
            inbox,
            thread: Some(thread),
        })
    }

    pub fn show(&self, t: f64) {
        let _ = self.tx.send(Command::Show(t));
    }

    pub fn play(&self, from: f64, start: f64, end: f64) {
        let _ = self.tx.send(Command::Play { from, start, end });
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }

    /// Everything the thread has posted since the last call.
    pub fn take(&self) -> Inbox {
        std::mem::take(&mut *self.inbox.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Ask the thread to stop (it kills its ffmpeg) and hand back its handle to join.
    pub fn stop(&mut self) -> Option<JoinHandle<()>> {
        let _ = self.tx.send(Command::Quit);
        self.thread.take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Quit);
    }
}

impl Source {
    fn post(&self, fill: impl FnOnce(&mut Inbox)) {
        fill(&mut self.inbox.lock().unwrap_or_else(PoisonError::into_inner));
        // SAFETY: PostMessageW may be called from any thread; a destroyed window only makes
        // it fail.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.window as *mut _)),
                self.message,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    /// The clip's length from ffmpeg's banner.
    fn probe(&self) -> Option<f64> {
        let output = command(&self.ffmpeg, &probe_args(&self.input))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        parse_duration(&String::from_utf8_lossy(&output.stderr))
    }

    fn spawn(&self, args: &[String]) -> Option<Decoder> {
        let mut child = command(&self.ffmpeg, args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        // Drained on a thread of its own so a chatty ffmpeg never stalls on a full pipe.
        let stderr = StderrTail::spawn(child.stderr.take());
        let stdout = child.stdout.take()?;
        Some(Decoder {
            child,
            stdout,
            stderr,
        })
    }

    /// Decode one frame at `t` and post it (a failed decode keeps the old picture).
    fn show(&self, t: f64) {
        let Some(mut decoder) = self.spawn(&frame_args(&self.input, t, self.size)) else {
            return;
        };
        if let Some(image) = decoder.next_frame(self.size) {
            self.post(|inbox| inbox.frame = Some(Frame { time: t, image }));
        }
    }
}

/// One running ffmpeg decode.
struct Decoder {
    child: Child,
    stdout: ChildStdout,
    stderr: StderrTail,
}

impl Decoder {
    /// The next whole frame, or `None` at the end of the run.
    fn next_frame(&mut self, size: FrameSize) -> Option<BgraImage> {
        let mut pixels = vec![0u8; size.frame_len()];
        self.stdout.read_exact(&mut pixels).ok()?;
        BgraImage::from_pixels(size.width, size.height, pixels)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.stderr.finish();
    }
}

/// A playback run in progress.
struct Run {
    decoder: Decoder,
    /// Where this run started, and the loop span.
    from: f64,
    start: f64,
    end: f64,
    started: Instant,
    index: u64,
}

/// What the thread does next.
enum Next {
    Idle,
    Playing(Run),
    Quit,
}

fn run(source: &Source, rx: &Receiver<Command>) {
    let duration = source.probe();
    source.post(|inbox| inbox.opened = Some(duration));
    let mut next = Next::Idle;
    loop {
        next = match next {
            Next::Quit => return,
            Next::Idle => match rx.recv() {
                Ok(cmd) => apply(source, rx, cmd),
                Err(_) => return,
            },
            Next::Playing(run) => play_one(source, rx, run),
        };
    }
}

/// Act on `cmd`, folding any commands queued behind it (a scrub drag sends many).
fn apply(source: &Source, rx: &Receiver<Command>, cmd: Command) -> Next {
    let mut cmd = cmd;
    loop {
        match rx.try_recv() {
            Ok(newer) => cmd = newer,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => return Next::Quit,
        }
    }
    match cmd {
        Command::Show(t) => {
            source.show(t);
            Next::Idle
        }
        Command::Play { from, start, end } => start_run(source, from, start, end),
        Command::Pause => Next::Idle,
        Command::Quit => Next::Quit,
    }
}

fn start_run(source: &Source, from: f64, start: f64, end: f64) -> Next {
    if end - from <= 0.0 {
        return Next::Idle;
    }
    let args = playback_args(&source.input, from, end, source.fps, source.size);
    match source.spawn(&args) {
        Some(decoder) => Next::Playing(Run {
            decoder,
            from,
            start,
            end,
            started: Instant::now(),
            index: 0,
        }),
        None => Next::Idle,
    }
}

/// Show the next frame of `run` on time, or loop at its end; a command cuts it short.
fn play_one(source: &Source, rx: &Receiver<Command>, mut run: Run) -> Next {
    match rx.try_recv() {
        Ok(cmd) => {
            // Stop this ffmpeg before the command starts another.
            drop(run);
            return apply(source, rx, cmd);
        }
        Err(TryRecvError::Disconnected) => return Next::Quit,
        Err(TryRecvError::Empty) => {}
    }
    let Some(image) = run.decoder.next_frame(source.size) else {
        // The end of the span: loop from its start (C# `LoopToStart`).
        let (start, end) = (run.start, run.end);
        drop(run);
        if end - start <= 0.0 {
            source.post(|inbox| inbox.stopped = true);
            return Next::Idle;
        }
        return start_run(source, start, start, end);
    };
    let offset = run.index as f64 / source.fps as f64;
    let due = run.started + Duration::from_secs_f64(offset);
    let wait = due.saturating_duration_since(Instant::now());
    if !wait.is_zero() {
        match rx.recv_timeout(wait) {
            Ok(cmd) => {
                drop(run);
                return apply(source, rx, cmd);
            }
            Err(RecvTimeoutError::Disconnected) => return Next::Quit,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    let time = frame_time(run.from, run.index, source.fps);
    source.post(|inbox| inbox.frame = Some(Frame { time, image }));
    run.index += 1;
    Next::Playing(run)
}
