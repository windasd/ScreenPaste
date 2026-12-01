//! Frame rate, frame size and pacing of a recording (C# `ScreenRecorder` and the pump loop
//! of `AudioCapture`), and the HUD's elapsed-time label.

use std::time::Duration;

/// The recordable frame rates (C# `Math.Clamp(fps, 2, 30)`).
pub const MIN_FPS: i32 = 2;
pub const MAX_FPS: i32 = 30;

/// The settings' frame rate, clamped to what the recorder supports.
pub fn clamp_fps(fps: i32) -> u32 {
    fps.clamp(MIN_FPS, MAX_FPS) as u32
}

/// The encoded frame size for a region: at least 2×2 and even on both sides, as H.264 (MP4)
/// requires and GIF/WebP do not mind.
pub fn even_frame_size(width: i32, height: i32) -> (u32, u32) {
    let even = |v: i32| (v.max(2) & !1) as u32;
    (even(width), even(height))
}

/// Time between frames at `fps` (at least 1).
pub fn frame_interval(fps: u32) -> Duration {
    Duration::from_secs(1) / fps.max(1)
}

/// Keeps a loop ticking at a steady rate against a monotonic clock. When the loop falls
/// behind, the schedule rebases on the present instead of bursting to catch up.
///
/// Times are offsets from the loop's start, so the pacer is independent of any real clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pacer {
    interval: Duration,
    next: Duration,
}

impl Pacer {
    /// A pacer whose first tick is due at once.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: Duration::ZERO,
        }
    }

    /// True when the tick scheduled for `next` is due at `now`.
    pub fn is_due(&self, now: Duration) -> bool {
        now >= self.next
    }

    /// How long from `now` until the next tick is due (zero when it already is).
    pub fn until_due(&self, now: Duration) -> Duration {
        self.next.saturating_sub(now)
    }

    /// The due tick is done: schedule the following one and return how long to wait from
    /// `now`. Behind schedule, the next tick is due immediately and the schedule restarts
    /// from `now`.
    pub fn tick_done(&mut self, now: Duration) -> Duration {
        self.next += self.interval;
        if self.next > now {
            self.next - now
        } else {
            self.next = now;
            Duration::ZERO
        }
    }
}

/// `mm:ss` of a running recording; minutes keep counting past an hour (C#
/// `{(int)t.TotalMinutes:00}:{t.Seconds:00}`).
pub fn elapsed_label(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn fps_is_clamped_to_the_supported_range() {
        assert_eq!(clamp_fps(0), 2);
        assert_eq!(clamp_fps(-5), 2);
        assert_eq!(clamp_fps(15), 15);
        assert_eq!(clamp_fps(60), 30);
    }

    #[test]
    fn frame_size_is_even_and_at_least_two() {
        assert_eq!(even_frame_size(641, 479), (640, 478));
        assert_eq!(even_frame_size(640, 480), (640, 480));
        assert_eq!(even_frame_size(1, 0), (2, 2));
        assert_eq!(even_frame_size(-10, 3), (2, 2));
    }

    #[test]
    fn frame_interval_divides_a_second() {
        assert_eq!(frame_interval(10), ms(100));
        assert_eq!(frame_interval(30), Duration::from_nanos(33_333_333));
        assert_eq!(frame_interval(0), Duration::from_secs(1));
    }

    #[test]
    fn pacer_waits_out_the_rest_of_each_interval() {
        let mut p = Pacer::new(ms(100));
        assert!(p.is_due(Duration::ZERO));
        assert_eq!(p.tick_done(ms(30)), ms(70));
        assert!(!p.is_due(ms(99)));
        assert_eq!(p.until_due(ms(60)), ms(40));
        assert!(p.is_due(ms(100)));
        assert_eq!(p.tick_done(ms(120)), ms(80));
    }

    #[test]
    fn pacer_rebases_instead_of_bursting_when_behind() {
        let mut p = Pacer::new(ms(100));
        // The first frame took 350 ms: no catch-up burst of three frames.
        assert_eq!(p.tick_done(ms(350)), Duration::ZERO);
        assert_eq!(p.until_due(ms(350)), Duration::ZERO);
        // The schedule continues from 350 ms.
        assert_eq!(p.tick_done(ms(360)), ms(90));
    }

    #[test]
    fn elapsed_label_counts_minutes_past_an_hour() {
        assert_eq!(elapsed_label(Duration::ZERO), "00:00");
        assert_eq!(elapsed_label(ms(65_900)), "01:05");
        assert_eq!(elapsed_label(Duration::from_secs(3_725)), "62:05");
    }
}
