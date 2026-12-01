//! Re-encoding (a trimmed span of) the intermediate recording into the final format
//! (C# `RecordingExporter`): the ffmpeg command line, with optional blur/pixelate regions and
//! a static annotation overlay, and the parsing of ffmpeg's `-progress` stream.

use crate::geom::PixelRect;

use super::ffmpeg_args::{AUDIO_CODEC_ARGS, codec_args, filter_fragment, output_args};
use super::format::RecordingFormat;

/// Starts closer to zero than this are not worth a seek.
const MIN_SEEK_SECONDS: f64 = 0.0005;

/// A region of the recording to blur or pixelate, in video pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurRegion {
    pub rect: PixelRect,
    /// Pixelate (block size `strength`) instead of a Gaussian blur (sigma `strength`).
    pub mosaic: bool,
    pub strength: f64,
}

/// One export: what to read, what to write, and what to do on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest<'a> {
    pub input: &'a str,
    pub output: &'a str,
    pub format: RecordingFormat,
    pub start_seconds: f64,
    /// `None` exports to the end of the input.
    pub duration_seconds: Option<f64>,
    pub fps: u32,
    /// A transparent PNG of the annotations, burnt in for the whole clip.
    pub overlay_png: Option<&'a str>,
    pub blur_regions: &'a [BlurRegion],
}

/// The full ffmpeg argument list for `req`, ending with `-progress pipe:1 -nostats <output>`.
pub fn export_args(req: &ExportRequest<'_>) -> Vec<String> {
    let mut args = vec!["-y".to_owned()];
    if req.start_seconds > MIN_SEEK_SECONDS {
        // -ss before -i: fast keyframe seek, then frame-accurate decode-forward.
        args.push("-ss".to_owned());
        args.push(format_decimal(req.start_seconds, 3));
    }
    args.push("-i".to_owned());
    args.push(req.input.to_owned());
    if let Some(png) = req.overlay_png {
        // A still image; overlay's default repeatlast keeps it visible for the whole clip.
        args.push("-i".to_owned());
        args.push(png.to_owned());
    }
    if let Some(duration) = req.duration_seconds {
        // Trims audio and video together, keeping them in sync.
        args.push("-t".to_owned());
        args.push(format_decimal(duration, 3));
    }

    // Only MP4 carries audio; GIF/WebP are silent formats, so their tracks are dropped.
    let want_audio = req.format.carries_audio();
    if req.overlay_png.is_none() && req.blur_regions.is_empty() {
        // No explicit map: ffmpeg picks the video (and the audio, if any); -vf applies to
        // the video stream.
        if !want_audio {
            args.push("-an".to_owned());
        }
        args.extend(output_args(req.format, req.fps));
    } else {
        let (graph, final_label) =
            filter_graph(req.format, req.overlay_png.is_some(), req.blur_regions);
        args.extend(["-filter_complex".to_owned(), graph]);
        args.extend(["-map".to_owned(), final_label]);
        if want_audio {
            // The recording's audio, if it has any.
            args.extend(["-map".to_owned(), "0:a?".to_owned()]);
        } else {
            args.push("-an".to_owned());
        }
        args.extend(codec_args(req.format, req.fps));
    }

    if want_audio {
        args.extend(AUDIO_CODEC_ARGS.iter().map(|s| (*s).to_owned()));
    }
    args.extend(["-progress", "pipe:1", "-nostats"].map(str::to_owned));
    args.push(req.output.to_owned());
    args
}

/// The `-filter_complex` graph and the label of its last output: `[0:v]` → annotation overlay
/// → per-region split/crop/blur/overlay → the format's tail (palette for GIF, pixel format for
/// MP4).
pub fn filter_graph(
    format: RecordingFormat,
    has_overlay: bool,
    blurs: &[BlurRegion],
) -> (String, String) {
    let mut chains = Vec::new();
    let mut current = "[0:v]".to_owned();

    // Annotations are burnt in first so the blur regions, which the editor paints over
    // everything, obscure the strokes and shapes under them too.
    if has_overlay {
        chains.push(format!("{current}[1:v]overlay=0:0[va]"));
        current = "[va]".to_owned();
    }

    for (i, blur) in blurs.iter().enumerate() {
        let r = blur.rect;
        let effect = if blur.mosaic {
            let block = (blur.strength as i32).max(2);
            format!("pixelize=w={block}:h={block}")
        } else {
            format!("gblur=sigma={}", format_decimal(blur.strength, 1))
        };
        chains.push(format!("{current}split=2[bg{i}][fg{i}]"));
        chains.push(format!(
            "[fg{i}]crop={}:{}:{}:{},{effect}[bl{i}]",
            r.width, r.height, r.x, r.y
        ));
        chains.push(format!("[bg{i}][bl{i}]overlay=x={}:y={}[v{i}]", r.x, r.y));
        current = format!("[v{i}]");
    }

    let final_label = match filter_fragment(format) {
        Some(fragment) => {
            chains.push(format!("{current}{fragment}[vout]"));
            "[vout]".to_owned()
        }
        None => current,
    };
    (chains.join(";"), final_label)
}

/// Progress in `[0, 1]` from one line of ffmpeg's `-progress` output, or `None` for lines that
/// say nothing about it.
pub fn parse_progress(line: &str, duration_seconds: f64) -> Option<f64> {
    if duration_seconds <= 0.0 {
        return None;
    }
    let seconds = if let Some(us) = line.strip_prefix("out_time_us=") {
        us.trim().parse::<i64>().ok()? as f64 / 1_000_000.0
    } else if let Some(time) = line.strip_prefix("out_time=") {
        parse_clock(time.trim())?
    } else if line.starts_with("progress=end") {
        duration_seconds
    } else {
        return None;
    };
    Some((seconds / duration_seconds).clamp(0.0, 1.0))
}

/// `HH:MM:SS.ffffff` (hours may exceed 23, a leading `-` negates) in seconds.
pub(super) fn parse_clock(text: &str) -> Option<f64> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let mut parts = body.split(':');
    let hours: f64 = parts.next()?.parse::<u64>().ok()? as f64;
    let minutes: f64 = parts.next()?.parse::<u64>().ok()? as f64;
    let seconds: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !seconds.is_finite() {
        return None;
    }
    let total = hours * 3600.0 + minutes * 60.0 + seconds;
    Some(if negative { -total } else { total })
}

/// `value` with at most `decimals` decimals and no trailing zeros, like .NET's `"0.###"`
/// (invariant culture: always a dot).
pub fn format_decimal(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text.as_str()
    };
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(format: RecordingFormat) -> ExportRequest<'static> {
        ExportRequest {
            input: "in.mp4",
            output: "out",
            format,
            start_seconds: 0.0,
            duration_seconds: Some(5.0),
            fps: 15,
            overlay_png: None,
            blur_regions: &[],
        }
    }

    #[test]
    fn plain_gif_export_drops_audio_and_uses_vf() {
        let args = export_args(&request(RecordingFormat::Gif)).join(" ");
        assert_eq!(
            args,
            "-y -i in.mp4 -t 5 -an \
             -vf split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a \
             -loop 0 -progress pipe:1 -nostats out"
        );
    }

    #[test]
    fn trimmed_mp4_export_seeks_first_and_keeps_audio() {
        let req = ExportRequest {
            start_seconds: 1.25,
            duration_seconds: Some(2.5),
            ..request(RecordingFormat::Mp4)
        };
        let args = export_args(&req).join(" ");
        assert_eq!(
            args,
            "-y -ss 1.25 -i in.mp4 -t 2.5 -vf format=yuv420p -c:v libx264 -preset veryfast \
             -crf 20 -movflags +faststart -r 15 -c:a aac -b:a 192k -progress pipe:1 -nostats out"
        );
    }

    #[test]
    fn whole_clip_export_has_no_seek_or_duration() {
        let req = ExportRequest {
            start_seconds: 0.0004,
            duration_seconds: None,
            ..request(RecordingFormat::WebP)
        };
        let args = export_args(&req);
        assert!(!args.iter().any(|a| a == "-ss" || a == "-t"));
        assert_eq!(args[..3].join(" "), "-y -i in.mp4");
    }

    #[test]
    fn overlay_and_blur_use_a_filter_complex_with_optional_audio_map() {
        let blurs = [
            BlurRegion {
                rect: PixelRect::new(10, 20, 30, 40),
                mosaic: true,
                strength: 7.9,
            },
            BlurRegion {
                rect: PixelRect::new(1, 2, 3, 4),
                mosaic: false,
                strength: 6.24,
            },
        ];
        let req = ExportRequest {
            overlay_png: Some("ann.png"),
            blur_regions: &blurs,
            ..request(RecordingFormat::Mp4)
        };
        let args = export_args(&req);
        let graph_at = args
            .iter()
            .position(|a| a == "-filter_complex")
            .unwrap_or(0);
        assert_eq!(args[graph_at - 2..graph_at].join(" "), "-t 5");
        assert_eq!(
            args[graph_at + 1],
            "[0:v][1:v]overlay=0:0[va];[va]split=2[bg0][fg0];\
             [fg0]crop=30:40:10:20,pixelize=w=7:h=7[bl0];[bg0][bl0]overlay=x=10:y=20[v0];\
             [v0]split=2[bg1][fg1];[fg1]crop=3:4:1:2,gblur=sigma=6.2[bl1];\
             [bg1][bl1]overlay=x=1:y=2[v1];[v1]format=yuv420p[vout]"
        );
        assert_eq!(
            args[graph_at + 2..graph_at + 6].join(" "),
            "-map [vout] -map 0:a?"
        );
        assert_eq!(args[1..5].join(" "), "-i in.mp4 -i ann.png");
    }

    #[test]
    fn webp_graph_ends_on_the_last_stage_label() {
        let blurs = [BlurRegion {
            rect: PixelRect::new(0, 0, 8, 8),
            mosaic: true,
            strength: 1.0,
        }];
        let (graph, label) = filter_graph(RecordingFormat::WebP, false, &blurs);
        assert_eq!(label, "[v0]");
        assert!(graph.contains("pixelize=w=2:h=2"));
        assert!(graph.starts_with("[0:v]split=2"));
    }

    #[test]
    fn silent_formats_with_filters_drop_audio() {
        let req = ExportRequest {
            overlay_png: Some("a.png"),
            ..request(RecordingFormat::Gif)
        };
        let args = export_args(&req);
        assert!(args.iter().any(|a| a == "-an"));
        assert!(!args.iter().any(|a| a == "0:a?" || a == "aac"));
    }

    #[test]
    fn progress_reads_microseconds_clock_time_and_end() {
        assert_eq!(parse_progress("out_time_us=2500000", 5.0), Some(0.5));
        assert_eq!(parse_progress("out_time=00:00:01.250000", 5.0), Some(0.25));
        assert_eq!(parse_progress("out_time=00:01:00.000000", 120.0), Some(0.5));
        assert_eq!(parse_progress("progress=end", 5.0), Some(1.0));
    }

    #[test]
    fn progress_clamps_and_ignores_other_lines() {
        assert_eq!(parse_progress("out_time_us=9000000", 5.0), Some(1.0));
        assert_eq!(parse_progress("out_time=-00:00:01.000000", 5.0), Some(0.0));
        assert_eq!(parse_progress("out_time_us=N/A", 5.0), None);
        assert_eq!(parse_progress("frame=12", 5.0), None);
        assert_eq!(parse_progress("progress=continue", 5.0), None);
        assert_eq!(parse_progress("out_time_us=1000", 0.0), None);
    }

    #[test]
    fn decimals_are_trimmed_like_dotnet_custom_formats() {
        assert_eq!(format_decimal(0.0, 3), "0");
        assert_eq!(format_decimal(1.5, 3), "1.5");
        assert_eq!(format_decimal(2.0, 3), "2");
        assert_eq!(format_decimal(1.23456, 3), "1.235");
        assert_eq!(format_decimal(12.04, 1), "12");
        assert_eq!(format_decimal(-0.0001, 3), "0");
    }
}
