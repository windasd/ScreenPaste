//! Region recording without Windows (C# `Recording/*`): the output formats and audio
//! sources, the ffmpeg command lines for recording and for exporting, frame pacing, the
//! audio conversion and mixing that feeds ffmpeg, and the geometry of the region selector
//! and the recording HUD. The Windows app (`crates/screenpaste/src/recording`) captures the
//! screen and the audio devices and runs ffmpeg with these.

pub mod audio_mix;
pub mod export;
pub mod ffmpeg_args;
pub mod format;
pub mod hud_layout;
pub mod region;
pub mod timing;
