//! The post-recording editor's timeline and playback rules (C# `RecordingEditorWindow`:
//! `MinTrimGap`, `TimeToX` / `XToTime`, the trim-handle drags, the I/O and arrow keys,
//! `FormatTime` and the play loop): which span of the clip is kept, where a press on the
//! timeline lands, and how times read. Pure, so it is unit tested.

/// A trim handle is grabbed this close to its centre, in px (C# `HandleHitPx`).
pub const HANDLE_HIT_PX: f64 = 8.0;
/// Playback wraps to the trim start this close to the trim end, in seconds (C# 0.02 s).
pub const LOOP_MARGIN_SECONDS: f64 = 0.02;
/// The shortest span a trim keeps, in seconds, unless two frames last longer.
const MIN_TRIM_SECONDS: f64 = 0.15;

/// `value` held to `[low, high]` without panicking on a reversed or NaN range (`low` wins).
fn hold(value: f64, low: f64, high: f64) -> f64 {
    let v = if value.is_nan() { low } else { value };
    v.min(high).max(low)
}

/// A finite, non-negative number of seconds (anything else is 0).
fn seconds(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Smallest allowed trimmed length: two frames, or 0.15 s, whichever is longer.
pub fn min_trim_gap(fps: u32) -> f64 {
    MIN_TRIM_SECONDS.max(2.0 / fps.max(1) as f64)
}

/// The kept span of the clip, in seconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trim {
    pub start: f64,
    pub end: f64,
}

impl Trim {
    /// The whole clip (what the editor opens with).
    pub fn whole(duration: f64) -> Trim {
        Trim {
            start: 0.0,
            end: seconds(duration),
        }
    }

    pub fn length(self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// The start moved to `t`, kept within the clip and at least `gap` before the end
    /// (the start handle and the I key).
    pub fn with_start(self, t: f64, gap: f64) -> Trim {
        let latest = (self.end - gap).max(0.0);
        Trim {
            start: hold(t, 0.0, latest),
            ..self
        }
    }

    /// The end moved to `t`, kept within the clip and at least `gap` after the start
    /// (the end handle and the O key).
    pub fn with_end(self, t: f64, gap: f64, duration: f64) -> Trim {
        let duration = seconds(duration);
        let earliest = (self.start + gap).min(duration);
        Trim {
            end: hold(t, earliest, duration),
            ..self
        }
    }

    /// Playback has reached the end of the span and wraps to its start.
    pub fn loops_at(self, position: f64) -> bool {
        position >= self.end - LOOP_MARGIN_SECONDS
    }

    /// Where pressing play starts: `position` when it is inside the span, else the start.
    pub fn play_from(self, position: f64) -> f64 {
        if position < self.start || self.loops_at(position) {
            self.start
        } else {
            position
        }
    }

    /// The export's `-ss` and `-t`: the span when the clip's length is known, else the whole
    /// clip from its start.
    pub fn export_span(self, duration: Option<f64>) -> (f64, Option<f64>) {
        match duration {
            Some(d) if d > 0.0 => (self.start, Some(self.length())),
            _ => (0.0, None),
        }
    }
}

/// What a press on the timeline takes hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grab {
    Start,
    End,
    /// Anywhere else: the playhead jumps there and follows the drag.
    Playhead,
}

/// Times ↔ x on a timeline `width` px wide that shows `duration` seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeAxis {
    pub duration: f64,
    pub width: f64,
}

impl TimeAxis {
    pub fn time_to_x(self, t: f64) -> f64 {
        if self.duration <= 0.0 {
            0.0
        } else {
            t / self.duration * self.width
        }
    }

    /// The time under `x`, held to the clip.
    pub fn x_to_time(self, x: f64) -> f64 {
        if self.duration <= 0.0 {
            0.0
        } else {
            hold(x / self.width.max(1.0), 0.0, 1.0) * self.duration
        }
    }

    /// What a press at `x` grabs: the nearer trim handle within [`HANDLE_HIT_PX`] (the start
    /// on a tie, as C# tried it first), else the playhead.
    pub fn grab(self, x: f64, trim: Trim) -> Grab {
        let to_start = (x - self.time_to_x(trim.start)).abs();
        let to_end = (x - self.time_to_x(trim.end)).abs();
        match (to_start <= HANDLE_HIT_PX, to_end <= HANDLE_HIT_PX) {
            (true, true) if to_end < to_start => Grab::End,
            (true, _) => Grab::Start,
            (false, true) => Grab::End,
            (false, false) => Grab::Playhead,
        }
    }
}

/// `t` held to the clip.
pub fn clamp_position(t: f64, duration: f64) -> f64 {
    hold(t, 0.0, seconds(duration))
}

/// One frame before (`direction` < 0) or after the position (the arrow keys).
pub fn step_frame(position: f64, fps: u32, direction: i32, duration: f64) -> f64 {
    let frame = 1.0 / fps.max(1) as f64;
    clamp_position(position + frame * direction.signum() as f64, duration)
}

/// `mm:ss.f` (C# `FormatTime`), rounded to the tenth; never negative.
pub fn format_time(seconds: f64) -> String {
    let tenths = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 10.0).round() as u64
    } else {
        0
    };
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        (tenths % 600) / 10,
        tenths % 10
    )
}

/// The transport's readout: the playhead's time, then the trimmed length.
pub fn time_readout(position: f64, trim: Trim) -> String {
    format!("{} / {}", format_time(position), format_time(trim.length()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_minimum_gap_is_two_frames_or_0_15_s() {
        assert_eq!(min_trim_gap(30), 0.15);
        assert_eq!(min_trim_gap(10), 0.2);
        assert_eq!(min_trim_gap(0), 2.0);
    }

    #[test]
    fn the_start_stays_inside_the_clip_and_before_the_end() {
        let trim = Trim::whole(10.0);
        assert_eq!(trim.with_start(3.0, 0.2).start, 3.0);
        assert_eq!(trim.with_start(-1.0, 0.2).start, 0.0);
        assert_eq!(trim.with_start(9.95, 0.2).start, 9.8);
        let short = Trim {
            start: 0.0,
            end: 0.1,
        };
        assert_eq!(short.with_start(5.0, 0.2).start, 0.0);
    }

    #[test]
    fn the_end_stays_inside_the_clip_and_after_the_start() {
        let trim = Trim {
            start: 2.0,
            end: 10.0,
        };
        assert_eq!(trim.with_end(5.0, 0.2, 10.0).end, 5.0);
        assert_eq!(trim.with_end(12.0, 0.2, 10.0).end, 10.0);
        assert_eq!(trim.with_end(2.1, 0.2, 10.0).end, 2.2);
        // A start near the end leaves the end at the clip's end.
        let late = Trim {
            start: 9.9,
            end: 10.0,
        };
        assert_eq!(late.with_end(0.0, 0.2, 10.0).end, 10.0);
    }

    #[test]
    fn nan_input_never_panics() {
        let trim = Trim::whole(f64::NAN);
        assert_eq!(trim.end, 0.0);
        assert_eq!(trim.with_start(f64::NAN, 0.2).start, 0.0);
        assert_eq!(clamp_position(f64::NAN, 5.0), 0.0);
    }

    #[test]
    fn play_restarts_at_the_start_outside_the_span_or_at_its_end() {
        let trim = Trim {
            start: 1.0,
            end: 4.0,
        };
        assert_eq!(trim.play_from(2.5), 2.5);
        assert_eq!(trim.play_from(0.5), 1.0);
        assert_eq!(trim.play_from(3.99), 1.0);
        assert!(trim.loops_at(3.985));
        assert!(!trim.loops_at(3.9));
    }

    #[test]
    fn the_export_span_is_the_trim_when_the_length_is_known() {
        let trim = Trim {
            start: 1.5,
            end: 4.0,
        };
        assert_eq!(trim.export_span(Some(6.0)), (1.5, Some(2.5)));
        assert_eq!(trim.export_span(None), (0.0, None));
        assert_eq!(trim.export_span(Some(0.0)), (0.0, None));
    }

    #[test]
    fn time_and_x_map_both_ways() {
        let axis = TimeAxis {
            duration: 8.0,
            width: 400.0,
        };
        assert_eq!(axis.time_to_x(2.0), 100.0);
        assert_eq!(axis.x_to_time(100.0), 2.0);
        assert_eq!(axis.x_to_time(-20.0), 0.0);
        assert_eq!(axis.x_to_time(900.0), 8.0);
        let empty = TimeAxis {
            duration: 0.0,
            width: 400.0,
        };
        assert_eq!(empty.time_to_x(3.0), 0.0);
        assert_eq!(empty.x_to_time(50.0), 0.0);
    }

    #[test]
    fn a_press_grabs_the_nearer_handle_or_the_playhead() {
        let axis = TimeAxis {
            duration: 10.0,
            width: 100.0,
        };
        let trim = Trim {
            start: 2.0,
            end: 8.0,
        };
        assert_eq!(axis.grab(25.0, trim), Grab::Start);
        assert_eq!(axis.grab(73.0, trim), Grab::End);
        assert_eq!(axis.grab(50.0, trim), Grab::Playhead);
        let tight = Trim {
            start: 5.0,
            end: 5.5,
        };
        assert_eq!(axis.grab(50.0, tight), Grab::Start);
        assert_eq!(axis.grab(56.0, tight), Grab::End);
        assert_eq!(axis.grab(52.5, tight), Grab::Start);
    }

    #[test]
    fn frame_steps_stay_inside_the_clip() {
        assert!((step_frame(1.0, 10, 1, 5.0) - 1.1).abs() < 1e-9);
        assert!((step_frame(1.0, 10, -3, 5.0) - 0.9).abs() < 1e-9);
        assert_eq!(step_frame(0.0, 10, -1, 5.0), 0.0);
        assert_eq!(step_frame(5.0, 10, 1, 5.0), 5.0);
    }

    #[test]
    fn times_read_as_minutes_seconds_and_tenths() {
        assert_eq!(format_time(0.0), "00:00.0");
        assert_eq!(format_time(-3.0), "00:00.0");
        assert_eq!(format_time(65.25), "01:05.3");
        assert_eq!(format_time(59.97), "01:00.0");
        assert_eq!(format_time(f64::INFINITY), "00:00.0");
        let trim = Trim {
            start: 1.0,
            end: 3.5,
        };
        assert_eq!(time_readout(1.2, trim), "00:01.2 / 00:02.5");
    }
}
