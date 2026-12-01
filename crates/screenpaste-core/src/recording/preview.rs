//! Decoding the editor's intermediate clip for its preview with ffmpeg (the C# editor played
//! it in a WPF `MediaElement`): reading the clip's length from ffmpeg's banner, one frame for
//! scrubbing, and a run of frames for playback, each frame as raw BGRA at the preview's size
//! on stdout. Pure, so it is unit tested.

use super::export::{format_decimal, parse_clock};

/// Seeks closer to zero than this are not worth an `-ss`.
const MIN_SEEK_SECONDS: f64 = 0.0005;

/// The pixel layout of every decoded frame: 4 bytes a pixel, alpha opaque.
pub const PREVIEW_PIXEL_FORMAT: &str = "bgra";

/// A decoded frame's size in px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

impl FrameSize {
    /// The bytes of one frame.
    pub fn frame_len(self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// The arguments that make ffmpeg print the clip's banner (its `Duration:` line) to stderr.
/// ffmpeg exits with an error, having no output to write; the banner is all that is read.
pub fn probe_args(input: &str) -> Vec<String> {
    ["-hide_banner", "-nostdin", "-i", input]
        .map(str::to_owned)
        .to_vec()
}

/// The clip's length in seconds from ffmpeg's banner (`  Duration: 00:00:05.07, start: ...`),
/// or `None` when it does not say (`Duration: N/A`) or says zero.
pub fn parse_duration(banner: &str) -> Option<f64> {
    let after = banner.split("Duration:").nth(1)?;
    let clock = after.split(',').next()?.trim();
    parse_clock(clock).filter(|d| d.is_finite() && *d > 0.0)
}

/// The shared head of both decodes: quiet, no stdin, a seek to `from` (before `-i`, so it is
/// fast and still frame-accurate), and the input.
fn decode_head(input: &str, from: f64) -> Vec<String> {
    let mut args = ["-hide_banner", "-nostdin", "-loglevel", "error"]
        .map(str::to_owned)
        .to_vec();
    if from > MIN_SEEK_SECONDS {
        args.push("-ss".to_owned());
        args.push(format_decimal(from, 3));
    }
    args.push("-i".to_owned());
    args.push(input.to_owned());
    args
}

/// The shared tail: no audio, `filters`, raw BGRA frames on stdout.
fn decode_tail(filters: String) -> Vec<String> {
    vec![
        "-an".to_owned(),
        "-vf".to_owned(),
        filters,
        "-f".to_owned(),
        "rawvideo".to_owned(),
        "-pix_fmt".to_owned(),
        PREVIEW_PIXEL_FORMAT.to_owned(),
        "pipe:1".to_owned(),
    ]
}

fn scale_filter(size: FrameSize) -> String {
    format!(
        "scale={}:{}:flags=bilinear",
        size.width.max(1),
        size.height.max(1)
    )
}

/// One frame at `at` seconds, scaled to `size` (scrubbing while paused).
pub fn frame_args(input: &str, at: f64, size: FrameSize) -> Vec<String> {
    let mut args = decode_head(input, at);
    args.extend(["-frames:v".to_owned(), "1".to_owned()]);
    args.extend(decode_tail(scale_filter(size)));
    args
}

/// Every frame from `from` to `until` seconds at a steady `fps`, scaled to `size` (playback).
pub fn playback_args(input: &str, from: f64, until: f64, fps: u32, size: FrameSize) -> Vec<String> {
    let mut args = decode_head(input, from);
    args.extend(["-t".to_owned(), format_decimal((until - from).max(0.0), 3)]);
    args.extend(decode_tail(format!(
        "fps={},{}",
        fps.max(1),
        scale_filter(size)
    )));
    args
}

/// When the `index`th frame of a playback run starting at `from` shows, in clip seconds.
pub fn frame_time(from: f64, index: u64, fps: u32) -> f64 {
    from + index as f64 / fps.max(1) as f64
}

/// The latest time a single-frame decode can show: a seek to the very end of the clip finds
/// no frame, so it shows the last one instead.
pub fn scrub_time(t: f64, duration: Option<f64>, fps: u32) -> f64 {
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
    match duration {
        Some(d) if d > 0.0 => t.min((d - 1.0 / fps.max(1) as f64).max(0.0)),
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: FrameSize = FrameSize {
        width: 640,
        height: 360,
    };

    #[test]
    fn the_duration_comes_from_the_banner() {
        let banner = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'rec.mp4':\n  Metadata:\n    \
                      major_brand     : isom\n  Duration: 00:01:05.07, start: 0.000000, \
                      bitrate: 1234 kb/s\n";
        assert_eq!(parse_duration(banner), Some(65.07));
        assert_eq!(parse_duration("  Duration: N/A, bitrate: N/A"), None);
        assert_eq!(parse_duration("  Duration: 00:00:00.00, start"), None);
        assert_eq!(parse_duration("no banner at all"), None);
    }

    #[test]
    fn a_scrub_decodes_one_scaled_frame() {
        let args = frame_args("in.mp4", 1.5, SIZE).join(" ");
        assert_eq!(
            args,
            "-hide_banner -nostdin -loglevel error -ss 1.5 -i in.mp4 -frames:v 1 -an \
             -vf scale=640:360:flags=bilinear -f rawvideo -pix_fmt bgra pipe:1"
        );
        let at_start = frame_args("in.mp4", 0.0, SIZE);
        assert!(!at_start.iter().any(|a| a == "-ss"));
    }

    #[test]
    fn playback_decodes_the_span_at_a_steady_rate() {
        let args = playback_args("in.mp4", 2.0, 4.25, 15, SIZE).join(" ");
        assert_eq!(
            args,
            "-hide_banner -nostdin -loglevel error -ss 2 -i in.mp4 -t 2.25 -an \
             -vf fps=15,scale=640:360:flags=bilinear -f rawvideo -pix_fmt bgra pipe:1"
        );
        let backwards = playback_args("in.mp4", 3.0, 1.0, 0, SIZE);
        assert!(backwards.windows(2).any(|w| w[0] == "-t" && w[1] == "0"));
        assert!(backwards.iter().any(|a| a.starts_with("fps=1,")));
    }

    #[test]
    fn probe_reads_the_input_only() {
        assert_eq!(
            probe_args("a b.mp4"),
            vec!["-hide_banner", "-nostdin", "-i", "a b.mp4"]
        );
    }

    #[test]
    fn frames_are_timed_from_the_start_of_the_run() {
        assert_eq!(frame_time(1.0, 0, 10), 1.0);
        assert_eq!(frame_time(1.0, 5, 10), 1.5);
        assert_eq!(SIZE.frame_len(), 640 * 360 * 4);
    }

    #[test]
    fn scrubbing_to_the_end_shows_the_last_frame() {
        assert!((scrub_time(5.0, Some(5.0), 10) - 4.9).abs() < 1e-9);
        assert_eq!(scrub_time(2.0, Some(5.0), 10), 2.0);
        assert_eq!(scrub_time(-1.0, Some(5.0), 10), 0.0);
        assert_eq!(scrub_time(7.0, None, 10), 7.0);
        assert_eq!(scrub_time(0.5, Some(0.05), 10), 0.0);
    }
}
