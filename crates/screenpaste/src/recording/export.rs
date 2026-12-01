//! Running an export of the intermediate recording (C# `RecordingExporter.ExportAsync`) on
//! the calling worker thread, reporting progress from ffmpeg's `-progress` stream and
//! stopping when asked to.

use std::fmt;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use screenpaste_core::recording::export::{ExportRequest, export_args, parse_progress};

use super::ffmpeg::{StderrTail, command};

/// Why an export produced no file.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ExportError {
    /// The user cancelled it.
    Cancelled,
    /// ffmpeg could not start or failed; the text says why (for the log).
    Failed(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Cancelled => f.write_str("the export was cancelled"),
            ExportError::Failed(reason) => f.write_str(reason),
        }
    }
}

/// Export `req` with `ffmpeg`, calling `on_progress` with values in `[0, 1]` (only when the
/// request has a duration to measure against, and 1.0 on success). Setting `cancel` stops
/// ffmpeg at its next progress report (about twice a second). A failed or cancelled export
/// leaves no partial output behind. Blocks until ffmpeg exits.
pub(super) fn run(
    ffmpeg: &Path,
    req: &ExportRequest<'_>,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(f64),
) -> Result<(), ExportError> {
    let mut child = command(ffmpeg, &export_args(req))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ExportError::Failed(e.to_string()))?;
    let mut stderr = StderrTail::spawn(child.stderr.take());

    let mut cancelled = false;
    if let Some(stdout) = child.stdout.take() {
        // Read to the end whatever arrives: closing stdout early would fail ffmpeg's writes.
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if !cancelled && cancel.load(Ordering::Acquire) {
                // Killing ffmpeg closes its stdout, which ends this loop.
                cancelled = true;
                let _ = child.kill();
            }
            let text = String::from_utf8_lossy(&line);
            if let Some(p) = req
                .duration_seconds
                .and_then(|duration| parse_progress(text.trim_end(), duration))
            {
                on_progress(p);
            }
            line.clear();
        }
    }

    let status = child.wait();
    let diagnostics = stderr.finish();
    let output = Path::new(req.output);
    let cancelled = cancelled || cancel.load(Ordering::Acquire);
    match status {
        Ok(s) if s.success() && !cancelled && output.is_file() => {
            on_progress(1.0);
            Ok(())
        }
        Ok(_) if cancelled => {
            let _ = std::fs::remove_file(output);
            Err(ExportError::Cancelled)
        }
        Ok(s) => {
            let _ = std::fs::remove_file(output);
            Err(ExportError::Failed(format!(
                "ffmpeg export exited with {s}:\n{diagnostics}"
            )))
        }
        Err(e) => {
            let _ = std::fs::remove_file(output);
            Err(ExportError::Failed(e.to_string()))
        }
    }
}
