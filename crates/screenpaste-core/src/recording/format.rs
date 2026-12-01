//! What a recording is saved as and which audio goes into it (C# `RecordingFormat.cs` and
//! `AudioSource.cs`), parsed from and written back to the settings tokens.

/// Output container/codec for a screen recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RecordingFormat {
    #[default]
    Gif,
    Mp4,
    WebP,
}

impl RecordingFormat {
    /// Parse a settings string ("gif" | "mp4" | "webp"); anything else is GIF.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "mp4" => RecordingFormat::Mp4,
            "webp" => RecordingFormat::WebP,
            _ => RecordingFormat::Gif,
        }
    }

    /// File extension including the leading dot.
    pub fn extension(self) -> &'static str {
        match self {
            RecordingFormat::Gif => ".gif",
            RecordingFormat::Mp4 => ".mp4",
            RecordingFormat::WebP => ".webp",
        }
    }

    /// Lower-case settings token.
    pub fn token(self) -> &'static str {
        match self {
            RecordingFormat::Gif => "gif",
            RecordingFormat::Mp4 => "mp4",
            RecordingFormat::WebP => "webp",
        }
    }

    /// Only MP4 carries audio; GIF and WebP are silent formats.
    pub fn carries_audio(self) -> bool {
        self == RecordingFormat::Mp4
    }
}

/// True when a recording to `format` has an audio track. `None` is the near-lossless
/// intermediate MP4 the post-recording editor works from, which keeps the audio for it.
pub fn container_carries_audio(format: Option<RecordingFormat>) -> bool {
    format.is_none_or(RecordingFormat::carries_audio)
}

/// Which audio to mux into a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AudioSource {
    /// Silent.
    #[default]
    None,
    /// WASAPI loopback of the default render device.
    System,
    /// The default capture device.
    Microphone,
    /// System and microphone, mixed.
    Both,
}

impl AudioSource {
    /// Parse a settings string ("none" | "system" | "mic" | "microphone" | "both"); anything
    /// else is silent.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" => AudioSource::System,
            "mic" | "microphone" => AudioSource::Microphone,
            "both" => AudioSource::Both,
            _ => AudioSource::None,
        }
    }

    /// Lower-case settings token.
    pub fn token(self) -> &'static str {
        match self {
            AudioSource::None => "none",
            AudioSource::System => "system",
            AudioSource::Microphone => "mic",
            AudioSource::Both => "both",
        }
    }

    pub fn wants_system(self) -> bool {
        matches!(self, AudioSource::System | AudioSource::Both)
    }

    pub fn wants_mic(self) -> bool {
        matches!(self, AudioSource::Microphone | AudioSource::Both)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_format_tokens_case_and_space_insensitively() {
        assert_eq!(RecordingFormat::parse("mp4"), RecordingFormat::Mp4);
        assert_eq!(RecordingFormat::parse(" WebP "), RecordingFormat::WebP);
        assert_eq!(RecordingFormat::parse("GIF"), RecordingFormat::Gif);
    }

    #[test]
    fn unknown_or_empty_format_falls_back_to_gif() {
        assert_eq!(RecordingFormat::parse(""), RecordingFormat::Gif);
        assert_eq!(RecordingFormat::parse("avi"), RecordingFormat::Gif);
    }

    #[test]
    fn format_tokens_round_trip_and_extensions_match() {
        for f in [
            RecordingFormat::Gif,
            RecordingFormat::Mp4,
            RecordingFormat::WebP,
        ] {
            assert_eq!(RecordingFormat::parse(f.token()), f);
            assert_eq!(f.extension(), format!(".{}", f.token()));
        }
    }

    #[test]
    fn only_mp4_and_the_intermediate_carry_audio() {
        assert!(container_carries_audio(None));
        assert!(container_carries_audio(Some(RecordingFormat::Mp4)));
        assert!(!container_carries_audio(Some(RecordingFormat::Gif)));
        assert!(!container_carries_audio(Some(RecordingFormat::WebP)));
    }

    #[test]
    fn parses_audio_sources_including_the_microphone_alias() {
        assert_eq!(AudioSource::parse("system"), AudioSource::System);
        assert_eq!(AudioSource::parse("mic"), AudioSource::Microphone);
        assert_eq!(AudioSource::parse("Microphone"), AudioSource::Microphone);
        assert_eq!(AudioSource::parse(" both "), AudioSource::Both);
        assert_eq!(AudioSource::parse("speakers"), AudioSource::None);
    }

    #[test]
    fn audio_source_tokens_round_trip() {
        for s in [
            AudioSource::None,
            AudioSource::System,
            AudioSource::Microphone,
            AudioSource::Both,
        ] {
            assert_eq!(AudioSource::parse(s.token()), s);
        }
    }

    #[test]
    fn audio_source_wants_the_right_devices() {
        assert!(!AudioSource::None.wants_system() && !AudioSource::None.wants_mic());
        assert!(AudioSource::System.wants_system() && !AudioSource::System.wants_mic());
        assert!(!AudioSource::Microphone.wants_system() && AudioSource::Microphone.wants_mic());
        assert!(AudioSource::Both.wants_system() && AudioSource::Both.wants_mic());
    }
}
