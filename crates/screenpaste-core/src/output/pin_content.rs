//! Port of `src/ScreenPaste/Output/PinContent.cs`.

use std::sync::Arc;

use crate::image::BgraImage;
use crate::output::pin_transform_state::PinTransformState;
use crate::settings::app_settings::AppSettings;

/// What a pin shows: its image, and the text it was made from when it came from text (the
/// clipboard paste fills that in), so the text can be copied back out. Replaceable: a file
/// dropped on the pin swaps in other content, keeping the pin's turn, zoom and place.
#[derive(Debug, Clone, PartialEq)]
pub struct PinContent {
    pub image: Arc<BgraImage>,
    pub source_text: Option<String>,
}

impl PinContent {
    /// Content made from an image: there is no text to copy back out.
    pub fn new(image: Arc<BgraImage>) -> Self {
        Self {
            image,
            source_text: None,
        }
    }

    /// Content drawn from `text`, which the pin keeps.
    pub fn with_text(image: Arc<BgraImage>, text: impl Into<String>) -> Self {
        Self {
            image,
            source_text: Some(text.into()),
        }
    }
}

/// A pin closed recoverably, as PinManager.RestoreLastClosed opens it again: what it showed,
/// where its image's top-left was (physical screen px), how it was turned, zoomed and faded,
/// and the settings it follows (shared, as the C# app shares one settings object).
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedPin {
    pub content: PinContent,
    pub left: i32,
    pub top: i32,
    pub state: PinTransformState,
    pub settings: Arc<AppSettings>,
}

#[cfg(test)]
mod tests {
    //! What a pin shows (its image, and the text it came from when it came from text), and
    //! what a pin closed recoverably keeps so it opens again as and where it was.

    use super::*;

    fn pixel() -> Arc<BgraImage> {
        Arc::new(BgraImage::new(1, 1))
    }

    #[test]
    fn content_from_an_image_has_no_source_text() {
        let image = pixel();

        let content = PinContent::new(Arc::clone(&image));

        assert!(Arc::ptr_eq(&image, &content.image));
        assert_eq!(None, content.source_text);
    }

    #[test]
    fn content_from_text_keeps_the_text() {
        let content = PinContent::with_text(pixel(), "hello");

        assert_eq!(Some("hello"), content.source_text.as_deref());
    }

    #[test]
    fn closed_pin_keeps_what_it_showed_where_it_was_and_how_it_was_turned() {
        // Arrange
        let content = PinContent::new(pixel());
        let state = PinTransformState::IDENTITY.rotate_clockwise().zoom_by(2.0);
        let settings = Arc::new(AppSettings::default());

        // Act
        let closed = ClosedPin {
            content: content.clone(),
            left: -120,
            top: 340,
            state,
            settings: Arc::clone(&settings),
        };

        // Assert
        assert!(Arc::ptr_eq(&content.image, &closed.content.image));
        assert_eq!(content, closed.content);
        assert_eq!((-120, 340), (closed.left, closed.top));
        assert_eq!(state, closed.state);
        assert!(Arc::ptr_eq(&settings, &closed.settings));
    }
}
