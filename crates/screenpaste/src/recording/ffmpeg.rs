//! Finding ffmpeg (C# `FFmpegLocator`) and running it for a live recording (C#
//! `FFmpegEncoder`): raw frames go to its stdin, mixed PCM to a named pipe, and the tail of
//! its stderr is kept for diagnosing a failed encode.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use screenpaste_core::recording::audio_mix::{MIX_CHANNELS, MIX_SAMPLE_RATE};
use screenpaste_core::recording::ffmpeg_args::{AudioInput, VideoInput, encoder_args};
use screenpaste_core::recording::format::RecordingFormat;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::pipe::AudioPipe;

/// How much of ffmpeg's stderr is kept.
const STDERR_TAIL_BYTES: usize = 4096;
/// How long ffmpeg may take to flush the file after its inputs end.
const FINISH_TIMEOUT: Duration = Duration::from_secs(120);
const EXIT_POLL: Duration = Duration::from_millis(50);

/// Names the ffmpeg to use, overriding the search: the path of `ffmpeg.exe` itself or of the
/// folder holding it. Meant for development: `scripts/fetch-ffmpeg.ps1` downloads ffmpeg into
/// `src/ScreenPaste/ffmpeg/`, where a `cargo run` build (in `target\debug`) cannot find it,
/// so point this variable there (`$env:SCREENPASTE_FFMPEG = "src\ScreenPaste\ffmpeg"`).
pub(super) const FFMPEG_ENV_VAR: &str = "SCREENPASTE_FFMPEG";

/// The ffmpeg to run, the first of [`candidates`] that exists; `None` when there is none.
pub(super) fn locate() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    candidates(
        std::env::var_os(FFMPEG_ENV_VAR).as_deref(),
        exe_dir.as_deref(),
        std::env::var_os("PATH").as_deref(),
    )
    .into_iter()
    .find(|candidate| candidate.is_file())
}

/// Where ffmpeg is looked for, in order: the [`FFMPEG_ENV_VAR`] override (the file, or
/// `ffmpeg.exe` in the folder it names), the bundled copy next to the app
/// (`ffmpeg\ffmpeg.exe`, then `ffmpeg.exe`), then `ffmpeg.exe` in each PATH folder.
fn candidates(
    override_path: Option<&OsStr>,
    exe_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Some(given) = override_path.filter(|p| !p.is_empty()) {
        let given = PathBuf::from(given);
        let names_exe = given
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        if names_exe {
            list.push(given);
        } else {
            list.push(given.join("ffmpeg.exe"));
            list.push(given);
        }
    }
    if let Some(dir) = exe_dir {
        list.push(dir.join("ffmpeg").join("ffmpeg.exe"));
        list.push(dir.join("ffmpeg.exe"));
    }
    if let Some(path) = path_var {
        list.extend(
            std::env::split_paths(path)
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(|dir| dir.join("ffmpeg.exe")),
        );
    }
    list
}

/// An ffmpeg command with `args` that opens no console window.
pub(super) fn command(ffmpeg: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args).creation_flags(CREATE_NO_WINDOW.0);
    cmd
}

/// Wait for `child` to exit, killing it after `timeout`; `None` when it had to be killed.
pub(super) fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(EXIT_POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Collects the last [`STDERR_TAIL_BYTES`] of ffmpeg's stderr on a thread of its own, so a
/// long run neither grows without bound nor stalls ffmpeg on a full pipe.
pub(super) struct StderrTail {
    text: Arc<Mutex<Vec<u8>>>,
    reader: Option<JoinHandle<()>>,
}

impl StderrTail {
    pub(super) fn spawn(stderr: Option<ChildStderr>) -> StderrTail {
        let text = Arc::new(Mutex::new(Vec::new()));
        let reader = stderr.and_then(|mut stderr| {
            let text = Arc::clone(&text);
            thread::Builder::new()
                .name("ScreenPaste ffmpeg stderr".to_owned())
                .spawn(move || {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = stderr.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let mut tail = text.lock().unwrap_or_else(PoisonError::into_inner);
                        tail.extend_from_slice(&buf[..n]);
                        let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                        tail.drain(..excess);
                    }
                })
                .ok()
        });
        StderrTail { text, reader }
    }

    /// The tail, once ffmpeg has closed stderr (call after it exited).
    pub(super) fn finish(&mut self) -> String {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let tail = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&tail).replace('\r', "\n")
    }
}

/// One recording's ffmpeg process. Dropped without [`Encoder::finish`] it does not kill
/// ffmpeg: its inputs end (stdin and the audio pipe close) and it finishes the file alone.
pub(super) struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    audio: Option<Arc<AudioPipe>>,
    stderr: StderrTail,
}

impl Encoder {
    /// Start ffmpeg writing `output`; `format` `None` records the editor's intermediate MP4.
    /// With `audio`, a named pipe for the mixed PCM becomes its second input.
    pub(super) fn spawn(
        ffmpeg: &Path,
        video: &VideoInput,
        format: Option<RecordingFormat>,
        output: &Path,
        audio: bool,
    ) -> io::Result<Encoder> {
        let pipe = if audio {
            Some(AudioPipe::create()?)
        } else {
            None
        };
        let audio_input = pipe.as_ref().map(|p| AudioInput {
            sample_rate: MIX_SAMPLE_RATE,
            channels: MIX_CHANNELS,
            pipe_path: p.path(),
        });
        let args = encoder_args(
            video,
            format,
            &output.to_string_lossy(),
            audio_input.as_ref(),
        );
        let mut child = command(ffmpeg, &args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let stderr = StderrTail::spawn(child.stderr.take());
        Ok(Encoder {
            child,
            stdin,
            audio: pipe,
            stderr,
        })
    }

    /// ffmpeg's stdin, for the capture thread; dropping it ends the video input.
    pub(super) fn take_video_input(&mut self) -> Option<ChildStdin> {
        self.stdin.take()
    }

    /// The audio pipe, for the audio pump.
    pub(super) fn audio_pipe(&self) -> Option<Arc<AudioPipe>> {
        self.audio.clone()
    }

    /// Stop ffmpeg at once, which also fails any write blocked on its inputs.
    pub(super) fn kill(&mut self) {
        let _ = self.child.kill();
    }

    /// End both inputs and wait for ffmpeg to write the file. `video_faulted` reports that
    /// feeding frames failed. Blocks for as long as ffmpeg needs: call it off the UI thread.
    pub(super) fn finish(mut self, video_faulted: bool) -> Result<(), String> {
        drop(self.stdin.take());
        let audio_faulted = self.audio.take().is_some_and(|pipe| {
            pipe.close();
            pipe.is_faulted()
        });
        let status = wait_with_timeout(&mut self.child, FINISH_TIMEOUT);
        let diagnostics = self.stderr.finish();
        match status {
            Some(s) if s.success() && !video_faulted && !audio_faulted => Ok(()),
            Some(s) => Err(format!(
                "ffmpeg exited with {s} (video fault: {video_faulted}, audio fault: \
                 {audio_faulted}):\n{diagnostics}"
            )),
            None => Err(format!("ffmpeg did not finish in time:\n{diagnostics}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_comes_first_as_a_file_or_a_folder() {
        let exe = Path::new(r"C:\App");
        let path = OsStr::new(r"C:\Bin;;D:\Tools");
        let list = candidates(Some(OsStr::new(r"E:\ff\ffmpeg.EXE")), Some(exe), Some(path));
        assert_eq!(list[0], PathBuf::from(r"E:\ff\ffmpeg.EXE"));
        assert_eq!(list[1], PathBuf::from(r"C:\App\ffmpeg\ffmpeg.exe"));
        let folder = candidates(Some(OsStr::new(r"E:\ff")), None, None);
        assert_eq!(
            folder,
            vec![PathBuf::from(r"E:\ff\ffmpeg.exe"), PathBuf::from(r"E:\ff")]
        );
    }

    #[test]
    fn without_an_override_the_bundled_copy_precedes_path() {
        let list = candidates(
            Some(OsStr::new("")),
            Some(Path::new(r"C:\App")),
            Some(OsStr::new(r"C:\Bin;;D:\Tools")),
        );
        assert_eq!(
            list,
            vec![
                PathBuf::from(r"C:\App\ffmpeg\ffmpeg.exe"),
                PathBuf::from(r"C:\App\ffmpeg.exe"),
                PathBuf::from(r"C:\Bin\ffmpeg.exe"),
                PathBuf::from(r"D:\Tools\ffmpeg.exe"),
            ]
        );
        assert!(candidates(None, None, None).is_empty());
    }
}
