//! Port of `src/ScreenPaste/Output/ClipboardService.cs` (`ClipFileName` and `IsStaleClip`;
//! the clipboard itself and the temp folder stay in the Windows app).
//!
//! Copy as file (Snipaste's Ctrl+Alt+C) writes the capture as a PNG to
//! `%TEMP%\ScreenPaste` and puts it on the clipboard as a file drop, so it pastes into
//! Explorer or an upload box; app startup deletes the copies older than a day. Anything else
//! in the folder (recording intermediates) is left alone.

use std::time::{Duration, SystemTime};

const CLIP_PREFIX: &str = "clip_";
const CLIP_EXTENSION: &str = ".png";

/// How long a copy-as-file PNG is kept: the startup cleanup deletes older ones.
pub const CLIP_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// A local date and time to the millisecond, as Win32 `GetLocalTime` gives it (C# `DateTime`
/// in local time).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LocalTimestamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
}

/// "clip_20261020_090507_042.png": local time to the millisecond, so two copies in the same
/// second do not overwrite each other.
pub fn clip_file_name(at: &LocalTimestamp) -> String {
    format!(
        "{CLIP_PREFIX}{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}{CLIP_EXTENSION}",
        at.year, at.month, at.day, at.hour, at.minute, at.second, at.millisecond
    )
}

/// A copy-as-file PNG (by its name, ignoring case) last written more than
/// [`CLIP_MAX_AGE`] before `now`.
pub fn is_stale_clip(file_name: &str, last_write: SystemTime, now: SystemTime) -> bool {
    starts_with_ignore_ascii_case(file_name, CLIP_PREFIX)
        && ends_with_ignore_ascii_case(file_name, CLIP_EXTENSION)
        && now
            .duration_since(last_write)
            .is_ok_and(|age| age > CLIP_MAX_AGE)
}

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn ends_with_ignore_ascii_case(text: &str, suffix: &str) -> bool {
    text.len()
        .checked_sub(suffix.len())
        .and_then(|start| text.as_bytes().get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

#[cfg(test)]
mod tests {
    //! Copy as file (Ctrl+Alt+C) writes the capture to %TEMP%\ScreenPaste so it can be pasted
    //! into Explorer or an upload box; app startup clears out the copies older than a day.
    //! Only the naming and the age rule are tested here: the clipboard itself needs a desktop.

    use super::*;

    const HOUR: Duration = Duration::from_secs(60 * 60);
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// 2026-10-20 12:00:00 UTC.
    fn now() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_792_497_600)
    }

    fn at(millisecond: u16) -> LocalTimestamp {
        LocalTimestamp {
            year: 2026,
            month: 10,
            day: 20,
            hour: 9,
            minute: 5,
            second: 7,
            millisecond,
        }
    }

    #[test]
    fn clip_file_name_is_a_timestamped_png_down_to_the_millisecond() {
        assert_eq!("clip_20261020_090507_042.png", clip_file_name(&at(42)));
    }

    #[test]
    fn clip_file_name_differs_for_two_copies_in_the_same_second() {
        assert_ne!(clip_file_name(&at(100)), clip_file_name(&at(101)));
    }

    #[test]
    fn is_stale_clip_only_for_clips_older_than_the_maximum_age() {
        let name = clip_file_name(&LocalTimestamp {
            year: 2026,
            month: 10,
            day: 20,
            hour: 12,
            ..LocalTimestamp::default()
        });

        assert!(is_stale_clip(
            &name,
            now() - DAY - Duration::from_secs(1),
            now()
        ));
        assert!(!is_stale_clip(&name, now() - 23 * HOUR, now()));
    }

    #[test]
    fn is_stale_clip_leaves_other_files_in_the_folder_alone() {
        for name in [
            "rec_0123456789abcdef.mp4", // a recording's intermediate clip
            "ov_0123456789abcdef.png",  // a recording export's overlay
            "clip_notes.txt",
            "ScreenPaste-update-setup.exe",
        ] {
            assert!(!is_stale_clip(name, now() - 30 * DAY, now()), "{name}");
        }
    }

    #[test]
    fn is_stale_clip_ignores_the_case_of_the_name() {
        assert!(is_stale_clip(
            "CLIP_20250101_000000_000.PNG",
            now() - 30 * DAY,
            now()
        ));
    }
}
