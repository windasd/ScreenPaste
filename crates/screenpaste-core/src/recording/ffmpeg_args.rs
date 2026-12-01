//! The ffmpeg command line of a live recording (C# `FFmpegEncoder.BuildArguments` and its
//! format tables, shared with the exporter).
//!
//! Raw frames arrive on ffmpeg's stdin; with audio, a second input of raw `f32le` PCM is read
//! from a Windows named pipe and muxed in. The output is either a final format or, with no
//! format, the near-lossless intermediate MP4 the post-recording editor works from.

use super::format::RecordingFormat;

/// Pixel layout of the frames on stdin: GDI's top-down BGRX, whose fourth byte is not alpha.
///
/// The C# app sent `bgra` with GDI+ filling the alpha byte with 255; a plain GDI capture leaves
/// that byte undefined, so it is declared padding instead (WebP and GIF would otherwise read it
/// as transparency).
pub const VIDEO_PIXEL_FORMAT: &str = "bgr0";

/// Near-lossless, very fast H.264 for the editor's intermediate file: `ultrafast` keeps the
/// live capture loop cheap, and the editor can decode it for preview.
pub const INTERMEDIATE_ARGS: [&str; 10] = [
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-crf",
    "12",
    "-vf",
    "format=yuv420p",
    "-movflags",
    "+faststart",
];

/// AAC audio for every output that carries sound.
pub const AUDIO_CODEC_ARGS: [&str; 4] = ["-c:a", "aac", "-b:a", "192k"];

/// The raw video arriving on stdin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoInput {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// The raw float PCM arriving on a named pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioInput<'a> {
    pub sample_rate: u32,
    pub channels: u16,
    /// `\\.\pipe\<name>`.
    pub pipe_path: &'a str,
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The full argument list for a live recording to `output`.
pub fn encoder_args(
    video: &VideoInput,
    format: Option<RecordingFormat>,
    output: &str,
    audio: Option<&AudioInput<'_>>,
) -> Vec<String> {
    let mut args = strings(&["-y", "-f", "rawvideo", "-pixel_format", VIDEO_PIXEL_FORMAT]);
    // Video input (input 0): raw frames over stdin.
    args.extend([
        "-video_size".to_owned(),
        format!("{}x{}", video.width, video.height),
        "-framerate".to_owned(),
        video.fps.to_string(),
        "-i".to_owned(),
        "pipe:0".to_owned(),
    ]);

    match audio {
        Some(a) => {
            // Audio input (input 1): raw float PCM over the named pipe.
            args.extend([
                "-f".to_owned(),
                "f32le".to_owned(),
                "-ar".to_owned(),
                a.sample_rate.to_string(),
                "-ac".to_owned(),
                a.channels.to_string(),
                "-i".to_owned(),
                a.pipe_path.to_owned(),
            ]);
            args.extend(strings(&["-map", "0:v:0", "-map", "1:a:0"]));
        }
        None => args.push("-an".to_owned()),
    }

    match format {
        Some(f) => args.extend(output_args(f, video.fps)),
        None => args.extend(strings(&INTERMEDIATE_ARGS)),
    }

    if audio.is_some() {
        args.extend(strings(&AUDIO_CODEC_ARGS));
    }
    args.push(output.to_owned());
    args
}

/// Filter and codec arguments for a final export (`-vf` plus [`codec_args`]).
pub fn output_args(format: RecordingFormat, fps: u32) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(fragment) = filter_fragment(format) {
        args.push("-vf".to_owned());
        args.push(fragment.to_owned());
    }
    args.extend(codec_args(format, fps));
    args
}

/// The format-specific tail of a filtergraph (no in/out labels), if any. Kept apart from
/// [`codec_args`] so the exporter can splice it into a `-filter_complex` graph after its blur
/// and overlay stages.
pub fn filter_fragment(format: RecordingFormat) -> Option<&'static str> {
    match format {
        RecordingFormat::Mp4 => Some("format=yuv420p"),
        RecordingFormat::WebP => None,
        // GIF: one-pass palette generation for good quality.
        RecordingFormat::Gif => {
            Some("split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a")
        }
    }
}

/// Encoder and muxer arguments for a final export (no filtergraph).
pub fn codec_args(format: RecordingFormat, fps: u32) -> Vec<String> {
    let fps = fps.to_string();
    match format {
        RecordingFormat::Mp4 => {
            let mut args = strings(&[
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "20",
                "-movflags",
                "+faststart",
                "-r",
            ]);
            args.push(fps);
            args
        }
        RecordingFormat::WebP => {
            let mut args = strings(&[
                "-c:v",
                "libwebp",
                "-lossless",
                "0",
                "-q:v",
                "75",
                "-loop",
                "0",
                "-r",
            ]);
            args.push(fps);
            args
        }
        RecordingFormat::Gif => strings(&["-loop", "0"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: VideoInput = VideoInput {
        width: 640,
        height: 480,
        fps: 15,
    };

    fn joined(args: &[String]) -> String {
        args.join(" ")
    }

    #[test]
    fn silent_gif_recording_reads_stdin_and_uses_the_palette_filter() {
        let args = encoder_args(&VIDEO, Some(RecordingFormat::Gif), "out.gif", None);
        assert_eq!(
            joined(&args),
            "-y -f rawvideo -pixel_format bgr0 -video_size 640x480 -framerate 15 -i pipe:0 -an \
             -vf split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a \
             -loop 0 out.gif"
        );
    }

    #[test]
    fn mp4_recording_with_audio_maps_both_inputs_and_encodes_aac() {
        let audio = AudioInput {
            sample_rate: 48_000,
            channels: 2,
            pipe_path: r"\\.\pipe\screenpaste_aud_1",
        };
        let args = encoder_args(&VIDEO, Some(RecordingFormat::Mp4), "out.mp4", Some(&audio));
        assert_eq!(
            joined(&args),
            "-y -f rawvideo -pixel_format bgr0 -video_size 640x480 -framerate 15 -i pipe:0 \
             -f f32le -ar 48000 -ac 2 -i \\\\.\\pipe\\screenpaste_aud_1 -map 0:v:0 -map 1:a:0 \
             -vf format=yuv420p -c:v libx264 -preset veryfast -crf 20 -movflags +faststart \
             -r 15 -c:a aac -b:a 192k out.mp4"
        );
    }

    #[test]
    fn intermediate_recording_is_near_lossless_ultrafast_h264() {
        let args = encoder_args(&VIDEO, None, "rec.mp4", None);
        let tail = joined(&args[args.iter().position(|a| a == "-an").unwrap_or(0)..]);
        assert_eq!(
            tail,
            "-an -c:v libx264 -preset ultrafast -crf 12 -vf format=yuv420p \
             -movflags +faststart rec.mp4"
        );
    }

    #[test]
    fn webp_has_no_filter_and_loops_forever() {
        assert_eq!(filter_fragment(RecordingFormat::WebP), None);
        assert_eq!(
            joined(&output_args(RecordingFormat::WebP, 30)),
            "-c:v libwebp -lossless 0 -q:v 75 -loop 0 -r 30"
        );
    }

    #[test]
    fn output_args_put_the_filter_before_the_codec() {
        assert_eq!(
            joined(&output_args(RecordingFormat::Mp4, 10)),
            "-vf format=yuv420p -c:v libx264 -preset veryfast -crf 20 -movflags +faststart -r 10"
        );
    }

    #[test]
    fn output_path_is_always_the_last_argument() {
        for format in [
            None,
            Some(RecordingFormat::Gif),
            Some(RecordingFormat::WebP),
        ] {
            let args = encoder_args(&VIDEO, format, r"C:\a b\c.gif", None);
            assert_eq!(args.last().map(String::as_str), Some(r"C:\a b\c.gif"));
        }
    }
}
