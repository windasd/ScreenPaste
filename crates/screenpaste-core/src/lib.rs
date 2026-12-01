//! The platform-independent core of ScreenPaste.
//!
//! Everything here is pure Rust with no Windows dependency, so it builds and is tested on
//! any platform: geometry and colours, keys and the shortcut tables, the annotation model
//! and the geometry of drawing, resizing and pins, settings and localization. The Windows
//! app (`crates/screenpaste`) drives it from Win32 messages and draws it with Direct2D.

pub mod color;
pub mod geom;
pub mod image;

pub mod capture;
pub mod editor;
pub mod input;
pub mod output;
pub mod recording;
pub mod rendering;
pub mod settings;
