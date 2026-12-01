//! Running an export of the intermediate recording (C# `RecordingExporter.ExportAsync`) on
//! the calling worker thread, reporting progress from ffmpeg's `-progress` stream.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Stdio;

use screenpaste_core::recording::export::{ExportRequest, export_args, parse_progress};

use super::ffmpeg::{StderrTail, command};

/// Export `req` with `ffmpeg`, calling `on_progress` with values in `[0, 1]` (only when the
/// request has a duration to measure against, and 1.0 on success). A failed export leaves
/// no partial output behind. Blocks until ffmpeg exits.
pub(super) fn run(
    ffmpeg: &Path,
    req: &ExportRequest<'_>,
    mut on_progress: impl FnMut(f64),
) -> Result<(), String> {
    let mut child = command(ffmpeg, &export_args(req))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stderr = StderrTail::spawn(child.stderr.take());

    if let Some(stdout) = child.stdout.take() {
        // Read to the end whatever arrives: closing stdout early would fail ffmpeg's writes.
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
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

    let status = child.wait().map_err(|e| e.to_string());
    let diagnostics = stderr.finish();
    let output = Path::new(req.output);
    match status {
        Ok(s) if s.success() && output.is_file() => {
            on_progress(1.0);
            Ok(())
        }
        Ok(s) => {
            let _ = std::fs::remove_file(output);
            Err(format!("ffmpeg export exited with {s}:\n{diagnostics}"))
        }
        Err(e) => {
            let _ = std::fs::remove_file(output);
            Err(e)
        }
    }
}
