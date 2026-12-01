//! What the paste hotkey pins from text (C# `TextPinRenderer.cs`): the text itself on a
//! panel in the theme's colours, wrapped at 800 DIPs (Snipaste's text pin), or a colour card
//! for a colour value. Drawn in physical px at the scale of the monitor the pin opens on,
//! so the text has its usual size there. Very long text is cut short with an ellipsis; the
//! pin keeps the whole text for Ctrl+Shift+C.

use screenpaste_core::color::Color;
use screenpaste_core::editor::color_format::{self, ColorFormatKind};
use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::image::BgraImage;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_WRAP, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand};
use windows::Win32::UI::WindowsAndMessaging::{
    NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::{HSTRING, Result};

use crate::app;
use crate::gfx::paint::Painter;
use crate::gfx::{d2d, dwrite, wic};
use crate::win;

const MAX_WIDTH_DIP: f64 = 800.0;
const MAX_HEIGHT_DIP: f64 = 2000.0;
const PADDING_DIP: f64 = 10.0;
const FONT_SIZE_DIP: f64 = 14.0;
/// More than fits the height; bounds the layout work.
const MAX_CHARS: usize = 20_000;
const SWATCH_WIDTH_DIP: f64 = 160.0;
const SWATCH_HEIGHT_DIP: f64 = 96.0;
const LABEL_HEIGHT_DIP: f64 = 44.0;
const LABEL_FONT_SIZE_DIP: f64 = 13.0;
const FALLBACK_FONT: &str = "Segoe UI";

/// The theme's window background and text colours (C# `Theme.WindowBg`, `Theme.Foreground`).
fn theme_colours() -> (Color, Color) {
    let theme = app::settings().theme.trim().to_ascii_lowercase();
    let dark = match theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => win::system_prefers_dark(),
    };
    if dark {
        (Color::from_rgb(0x2A, 0x2A, 0x2A), Color::WHITE)
    } else {
        (
            Color::from_rgb(0xFA, 0xFA, 0xFA),
            Color::from_rgb(0x20, 0x20, 0x20),
        )
    }
}

fn safe_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// The system's message font (WPF's `SystemFonts.MessageFontFamily`).
fn message_font() -> String {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: the struct is sized and outlives the call.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    let face = &metrics.lfMessageFont.lfFaceName;
    let len = face.iter().position(|&c| c == 0).unwrap_or(face.len());
    let name = String::from_utf16_lossy(&face[..len]);
    if ok && !name.trim().is_empty() {
        name
    } else {
        FALLBACK_FONT.to_owned()
    }
}

/// `text` laid out in the message font at `size` px, wrapping within `max_width`, cut with
/// an ellipsis past `max_height`.
fn layout(text: &str, size: f64, max_width: f64, max_height: f64) -> Result<IDWriteTextLayout> {
    let factory = dwrite()?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: plain DirectWrite calls; `wide` outlives CreateTextLayout, which copies it.
    unsafe {
        let format = factory.CreateTextFormat(
            &HSTRING::from(message_font()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size as f32,
            &HSTRING::from(win::ui_culture()),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        let layout =
            factory.CreateTextLayout(&wide, &format, max_width as f32, max_height as f32)?;
        let sign = factory.CreateEllipsisTrimmingSign(&format)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        layout.SetTrimming(&trimming, &sign)?;
        Ok(layout)
    }
}

/// The laid-out text's width (trailing spaces included) and height, the height no more
/// than the layout box's.
fn measure(layout: &IDWriteTextLayout, max_height: f64) -> Result<(f64, f64)> {
    let mut m = DWRITE_TEXT_METRICS::default();
    // SAFETY: m is a valid out pointer.
    unsafe { layout.GetMetrics(&mut m)? };
    Ok((
        f64::from(m.widthIncludingTrailingWhitespace),
        f64::from(m.height).min(max_height),
    ))
}

/// A text pin's size in px for text measuring (`text_w`, `text_h`) at `scale`: the text and
/// its padding, never wider than the maximum and at least one pixel.
pub(super) fn text_pin_size(text_w: f64, text_h: f64, scale: f64) -> (u32, u32) {
    let pad = PADDING_DIP * scale;
    let max_w = (MAX_WIDTH_DIP * scale).ceil();
    let w = (text_w + 2.0 * pad).ceil().clamp(1.0, max_w.max(1.0));
    let h = (text_h + 2.0 * pad).ceil().max(1.0);
    (w as u32, h as u32)
}

/// A colour card's label: its HEX (#AARRGGBB when not opaque) over its RGB values.
pub(super) fn color_label(color: Color) -> String {
    let hex = if color.a == u8::MAX {
        color_format::format(color, ColorFormatKind::Hex)
    } else {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            color.a, color.r, color.g, color.b
        )
    };
    format!(
        "{hex}\n{}",
        color_format::format(color, ColorFormatKind::Rgb)
    )
}

/// The text as a pin's image, `scale` physical px per DIP.
pub(super) fn render_text(text: &str, scale: f64) -> Option<BgraImage> {
    let scale = safe_scale(scale);
    let shown: String = text.chars().take(MAX_CHARS).collect();
    let pad = PADDING_DIP * scale;
    let max_height = MAX_HEIGHT_DIP * scale;
    let layout = layout(
        &shown,
        FONT_SIZE_DIP * scale,
        (MAX_WIDTH_DIP - 2.0 * PADDING_DIP) * scale,
        max_height,
    )
    .ok()?;
    let (tw, th) = measure(&layout, max_height).ok()?;
    let (w, h) = text_pin_size(tw, th, scale);
    let (background, foreground) = theme_colours();
    draw_canvas(w, h, |p| {
        p.fill_rect(Rect::new(0.0, 0.0, f64::from(w), f64::from(h)), background);
        p.push_clip(Rect::new(pad, pad, f64::from(w) - 2.0 * pad, max_height));
        p.text_layout(&layout, Point::new(pad, pad), foreground);
        p.pop_clip();
    })
    .ok()
}

/// A colour value as a card: a swatch of the colour over its HEX and RGB values.
pub(super) fn render_color(color: Color, scale: f64) -> Option<BgraImage> {
    let scale = safe_scale(scale);
    let width = (SWATCH_WIDTH_DIP * scale).round().max(1.0);
    let swatch = (SWATCH_HEIGHT_DIP * scale).round().max(1.0);
    let height = swatch + (LABEL_HEIGHT_DIP * scale).round();
    let label = layout(
        &color_label(color),
        LABEL_FONT_SIZE_DIP * scale,
        width,
        height,
    )
    .ok()?;
    // SAFETY: setting the alignment of our own layout.
    unsafe { label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER) }.ok()?;
    let (_, label_h) = measure(&label, height).ok()?;
    let (background, foreground) = theme_colours();
    let (w, h) = (width as u32, height as u32);
    draw_canvas(w, h, |p| {
        p.fill_rect(Rect::new(0.0, 0.0, width, height), background);
        p.fill_rect(Rect::new(0.0, 0.0, width, swatch), color);
        let y = swatch + (height - swatch - label_h) / 2.0;
        p.text_layout(&label, Point::new(0.0, y), foreground);
    })
    .ok()
}

/// A `w` x `h` image drawn by `draw` (premultiplied BGRA).
fn draw_canvas(w: u32, h: u32, draw: impl FnOnce(&Painter)) -> Result<BgraImage> {
    // SAFETY: a WIC-backed render target drawn once and read back; every object lives in
    // this function.
    unsafe {
        let bitmap =
            wic()?.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = d2d()?.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        // The image is scaled later: no colour fringes baked into it.
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let painter = Painter::new(&target)?;
        target.BeginDraw();
        draw(&painter);
        target.EndDraw(None, None)?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        BgraImage::from_pixels(w, h, pixels).ok_or_else(windows::core::Error::empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opaque_colour_reads_as_hex_over_rgb() {
        let label = color_label(Color::from_rgb(0x3D, 0xA9, 0xFC));

        assert_eq!(label, "#3DA9FC\nRGB(61, 169, 252)");
    }

    #[test]
    fn a_translucent_colour_keeps_its_alpha_in_the_hex() {
        let label = color_label(Color::from_argb(0x80, 0x3D, 0xA9, 0xFC));

        assert!(label.starts_with("#803DA9FC\n"));
    }

    #[test]
    fn a_text_pin_is_the_text_and_its_padding() {
        assert_eq!(text_pin_size(100.0, 20.0, 1.0), (120, 40));
        assert_eq!(text_pin_size(100.0, 20.0, 2.0), (140, 60));
    }

    #[test]
    fn a_text_pin_is_never_wider_than_the_maximum() {
        assert_eq!(text_pin_size(5000.0, 20.0, 1.0).0, 800);
        assert_eq!(text_pin_size(0.0, 0.0, 1.0), (20, 20));
    }
}
