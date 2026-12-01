//! The named pipe that carries the mixed audio to ffmpeg (the `NamedPipeServerStream` of C#
//! `FFmpegEncoder`).
//!
//! ffmpeg opens `\\.\pipe\<name>` as its second input right after it starts. A helper thread
//! waits for that connection so a slow (or failed) ffmpeg never blocks the recorder; audio
//! written before ffmpeg connects is dropped. Closing the server end is ffmpeg's end of input.

use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::HSTRING;

/// The pipe's outbound buffer: about 170 ms of the mixed stream.
const BUFFER_BYTES: u32 = 64 * 1024;

/// Makes pipe names unique within the process.
static NEXT_ID: AtomicU32 = AtomicU32::new(0);

/// The server end of one recording's audio pipe.
pub(super) struct AudioPipe {
    path: String,
    /// `None` once closed. Shared with the connector thread while it waits.
    file: Mutex<Option<Arc<File>>>,
    connected: Arc<AtomicBool>,
    faulted: AtomicBool,
    connector: Mutex<Option<JoinHandle<()>>>,
}

fn unique_path() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        r"\\.\pipe\screenpaste_aud_{}_{}_{nanos}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    )
}

impl AudioPipe {
    /// Create the pipe and start waiting for ffmpeg to connect.
    pub(super) fn create() -> io::Result<Arc<AudioPipe>> {
        let path = unique_path();
        // SAFETY: plain pipe creation with a valid name; the handle is checked below and
        // owned by the File from then on.
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(path.as_str()),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                BUFFER_BYTES,
                0,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a freshly created handle that nothing else owns.
        let file = Arc::new(unsafe { File::from_raw_handle(handle.0) });
        let connected = Arc::new(AtomicBool::new(false));

        let connector = {
            let file = Arc::clone(&file);
            let connected = Arc::clone(&connected);
            thread::Builder::new()
                .name("ScreenPaste audio pipe".to_owned())
                .spawn(move || {
                    // SAFETY: the handle belongs to `file`, which this thread keeps alive
                    // for the whole call.
                    let result = unsafe { ConnectNamedPipe(HANDLE(file.as_raw_handle()), None) };
                    // ERROR_PIPE_CONNECTED: ffmpeg connected before we started waiting.
                    let ok = match result {
                        Ok(()) => true,
                        Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                    };
                    connected.store(ok, Ordering::Release);
                })?
        };

        Ok(Arc::new(AudioPipe {
            path,
            file: Mutex::new(Some(file)),
            connected,
            faulted: AtomicBool::new(false),
            connector: Mutex::new(Some(connector)),
        }))
    }

    /// `\\.\pipe\<name>`, for ffmpeg's `-i`.
    pub(super) fn path(&self) -> &str {
        &self.path
    }

    /// True once a write failed (ffmpeg went away mid-recording).
    pub(super) fn is_faulted(&self) -> bool {
        self.faulted.load(Ordering::Acquire)
    }

    /// Feed PCM. Dropped until ffmpeg has connected, and after a failure or [`close`].
    /// Blocks while the pipe is full, so ffmpeg sets the pace; the lock is not held
    /// meanwhile, so [`close`] never waits on a write.
    ///
    /// [`close`]: AudioPipe::close
    pub(super) fn write(&self, pcm: &[u8]) {
        if !self.connected.load(Ordering::Acquire) || self.is_faulted() {
            return;
        }
        let file = self
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(file) = file {
            if (&*file).write_all(pcm).is_err() {
                self.faulted.store(true, Ordering::Release);
            }
        }
    }

    /// End ffmpeg's audio input. Idempotent. A write still in progress keeps the handle
    /// open until it returns; the recorder stops the pump first, so normally none is.
    pub(super) fn close(&self) {
        let connector = self
            .connector
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(connector) = connector {
            if !connector.is_finished() {
                self.release_waiting_connector();
            }
            let _ = connector.join();
        }
        // The connector's clone is gone, so (with no write in flight) this closes the handle.
        drop(
            self.file
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }

    /// ffmpeg never connected (it failed to start, or is still starting): connect a client of
    /// our own so the blocked `ConnectNamedPipe` returns. If ffmpeg got there first this
    /// fails harmlessly, and the connector has returned anyway.
    fn release_waiting_connector(&self) {
        // SAFETY: opening and immediately closing a client handle to our own pipe.
        unsafe {
            if let Ok(client) = CreateFileW(
                &HSTRING::from(self.path.as_str()),
                GENERIC_READ.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) {
                let _ = CloseHandle(client);
            }
        }
    }
}

impl Drop for AudioPipe {
    fn drop(&mut self) {
        self.close();
    }
}
