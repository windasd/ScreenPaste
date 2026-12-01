//! The pure rules of the post-recording editor (C# `RecordingEditorWindow`): how big the
//! preview is and where the frame sits in it, where a sticker lands and how the wheel resizes
//! it, which blur regions a drag draws and how ffmpeg crops them, the custom colour list, and
//! the composite a blur preview samples. Annotations live in video pixels (the clip's own
//! size), as in C#; the window maps them onto the preview.

use crate::color::Color;
use crate::geom::{PixelRect, Point, Rect, Size};
use crate::image::BgraImage;

/// The preview box is never smaller than this, in DIPs (C# `MinWidth` / `MinHeight`).
pub const MIN_PREVIEW_DIP: Size = Size::new(420.0, 200.0);
/// The preview may grow to this share of the work area (C# 0.85).
const WORK_AREA_SHARE: f64 = 0.85;
/// The preview is never squeezed below this height when fitting, in DIPs (C# 240).
const MIN_FIT_HEIGHT_DIP: f64 = 240.0;
/// A sticker starts at most this share of the video's size (C# 0.6).
const STICKER_START_SHARE: f64 = 0.6;
/// A sticker is never smaller than this, in video px (C# 16).
pub const STICKER_MIN_SIDE: f64 = 16.0;
/// One wheel notch grows or shrinks a sticker by this factor (C# 1.1).
const STICKER_WHEEL_FACTOR: f64 = 1.1;
/// A blur drag smaller than this either way is a stray click, in video px (C# 6).
pub const MIN_REGION_SIDE: f64 = 6.0;
/// ffmpeg's crop gets at least this many px either way (C# 2).
const MIN_CROP_SIDE: i32 = 2;
/// How many custom swatches are kept (C# `MaxCustomColors`).
pub const MAX_CUSTOM_COLORS: usize = 8;

/// The preview box for a `video`-px clip, in physical px: the clip at its own pixels, shrunk
/// to fit 85% of the `work` area less the window's `chrome_dip` (margins and control rows,
/// DIPs) at `scale`, never smaller than [`MIN_PREVIEW_DIP`] (C# `OnSourceInitialized`).
pub fn preview_box(video: Size, work: Size, scale: f64, chrome_dip: Size) -> Size {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let shown = Size::new(video.width.max(1.0) / scale, video.height.max(1.0) / scale);
    let max_w = MIN_PREVIEW_DIP
        .width
        .max(work.width / scale * WORK_AREA_SHARE - chrome_dip.width);
    let max_h = MIN_FIT_HEIGHT_DIP.max(work.height / scale * WORK_AREA_SHARE - chrome_dip.height);
    let fit = 1.0_f64.min(max_w / shown.width).min(max_h / shown.height);
    Size::new(
        (shown.width * fit).max(MIN_PREVIEW_DIP.width) * scale,
        (shown.height * fit).max(MIN_PREVIEW_DIP.height) * scale,
    )
}

/// `content` scaled uniformly (up or down) to fit `bounds` and centred in it, as WPF's
/// `Viewbox` with `Stretch.Uniform` shows the clip.
pub fn fit_centered(content: Size, bounds: Rect) -> Rect {
    if content.width <= 0.0 || content.height <= 0.0 || bounds.is_empty() {
        return Rect::new(bounds.x, bounds.y, 0.0, 0.0);
    }
    let k = (bounds.width / content.width).min(bounds.height / content.height);
    let (w, h) = (content.width * k, content.height * k);
    Rect::new(
        bounds.x + (bounds.width - w) / 2.0,
        bounds.y + (bounds.height - h) / 2.0,
        w,
        h,
    )
}

/// Where a just-chosen `image` goes on a `video`: within 60% of it keeping the aspect ratio,
/// never under [`STICKER_MIN_SIDE`], centred (C# `AddSticker`).
pub fn sticker_frame(image: Size, video: Size) -> Rect {
    let (iw, ih) = (image.width.max(1.0), image.height.max(1.0));
    let scale = 1.0_f64
        .min(video.width * STICKER_START_SHARE / iw)
        .min(video.height * STICKER_START_SHARE / ih);
    let w = (iw * scale).max(STICKER_MIN_SIDE);
    let h = (ih * scale).max(STICKER_MIN_SIDE);
    Rect::new((video.width - w) / 2.0, (video.height - h) / 2.0, w, h)
}

/// A sticker after one wheel notch (`grow` for a notch away from the user), resized about
/// its centre and never under [`STICKER_MIN_SIDE`].
pub fn wheel_resized(frame: Rect, grow: bool) -> Rect {
    let factor = if grow {
        STICKER_WHEEL_FACTOR
    } else {
        1.0 / STICKER_WHEEL_FACTOR
    };
    let w = (frame.width * factor).max(STICKER_MIN_SIDE);
    let h = (frame.height * factor).max(STICKER_MIN_SIDE);
    Rect::new(
        frame.x - (w - frame.width) / 2.0,
        frame.y - (h - frame.height) / 2.0,
        w,
        h,
    )
}

/// The blur or mosaic region a drag from `a` to `b` draws over a `video`: the dragged
/// rectangle inside the frame, in whole pixels, or `None` for a stray click (C#
/// `Interact_MouseUp`).
pub fn drawn_region(a: Point, b: Point, video: Size) -> Option<Rect> {
    let r = Rect::from_points(a, b).intersect(&Rect::new(0.0, 0.0, video.width, video.height));
    if r.is_empty() || r.width < MIN_REGION_SIDE || r.height < MIN_REGION_SIDE {
        return None;
    }
    Some(Rect::new(
        r.x.round(),
        r.y.round(),
        r.width.round().max(MIN_CROP_SIDE as f64),
        r.height.round().max(MIN_CROP_SIDE as f64),
    ))
}

/// A region (moved anywhere, perhaps partly off the frame) as ffmpeg's crop takes it: inside
/// the `video`, in whole pixels, at least 2 px either way; `None` when too little is left
/// (C# `CurrentBlurRegions`: crop rejects anything hanging outside the frame).
pub fn crop_region(frame: Rect, video: Size) -> Option<PixelRect> {
    let r = frame.intersect(&Rect::new(0.0, 0.0, video.width, video.height));
    if r.is_empty() || r.width < MIN_CROP_SIDE as f64 || r.height < MIN_CROP_SIDE as f64 {
        return None;
    }
    let x = r.x.round() as i32;
    let y = r.y.round() as i32;
    let max_w = video.width as i32 - x;
    let max_h = video.height as i32 - y;
    let w = (r.width.round() as i32).min(max_w);
    let h = (r.height.round() as i32).min(max_h);
    (w >= MIN_CROP_SIDE && h >= MIN_CROP_SIDE).then(|| PixelRect::new(x, y, w, h))
}

/// The same colour, ignoring alpha (a swatch shows as chosen for any opacity of its colour).
pub fn same_rgb(a: Color, b: Color) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b
}

/// `picked`'s colour at `current`'s alpha (a swatch keeps the tool's opacity).
pub fn recolored(current: Color, picked: Color) -> Color {
    picked.with_alpha(current.a)
}

/// The custom swatches from settings.json: the colours that parse, at most
/// [`MAX_CUSTOM_COLORS`], oldest first.
pub fn parse_custom_colors(hexes: &[String]) -> Vec<Color> {
    hexes
        .iter()
        .filter_map(|h| crate::editor::color_text::parse(h))
        .take(MAX_CUSTOM_COLORS)
        .collect()
}

/// `list` with `c` added at the end unless the palette or the list has it; the oldest goes
/// when there are too many (C# `AddCustomColor`).
pub fn with_custom_color(list: &[Color], c: Color, palette: &[Color]) -> Vec<Color> {
    if palette.contains(&c) || list.contains(&c) {
        return list.to_vec();
    }
    let mut out = list.to_vec();
    out.push(c);
    let excess = out.len().saturating_sub(MAX_CUSTOM_COLORS);
    out.drain(..excess);
    out
}

/// `list` without `c` (a right-click on its swatch).
pub fn without_custom_color(list: &[Color], c: Color) -> Vec<Color> {
    list.iter().copied().filter(|x| *x != c).collect()
}

/// `layer` drawn over `base` (premultiplied BGRA of one size): the video with the
/// annotations on it, which a blur region previews blurred (C# sampled `_contentStack`). A
/// layer of another size leaves the base as it is.
pub fn composite_over(base: &BgraImage, layer: &BgraImage) -> BgraImage {
    if base.width() != layer.width() || base.height() != layer.height() {
        return base.clone();
    }
    let mut out = base.clone();
    for (d, s) in out
        .pixels_mut()
        .chunks_exact_mut(4)
        .zip(layer.pixels().chunks_exact(4))
    {
        let inv = 255 - s[3] as u32;
        if inv == 255 {
            continue;
        }
        for c in 0..4 {
            let blended = s[c] as u32 + (d[c] as u32 * inv + 127) / 255;
            d[c] = blended.min(255) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Size, b: Size) -> bool {
        (a.width - b.width).abs() < 1e-6 && (a.height - b.height).abs() < 1e-6
    }

    #[test]
    fn a_small_clip_keeps_its_pixels_above_the_minimum() {
        let work = Size::new(1920.0, 1040.0);
        let chrome = Size::new(28.0, 210.0);
        let b = preview_box(Size::new(800.0, 600.0), work, 1.0, chrome);
        assert!(close(b, Size::new(800.0, 600.0)));
        let tiny = preview_box(Size::new(100.0, 50.0), work, 1.0, chrome);
        assert!(close(tiny, Size::new(420.0, 200.0)));
    }

    #[test]
    fn a_large_clip_shrinks_to_the_work_area() {
        let work = Size::new(1920.0, 1040.0);
        let chrome = Size::new(28.0, 210.0);
        let b = preview_box(Size::new(1920.0, 1080.0), work, 1.0, chrome);
        // Height-bound: 1040 * 0.85 - 210 = 674 DIPs.
        assert!((b.height - 674.0).abs() < 1e-6);
        assert!((b.width - 1920.0 * 674.0 / 1080.0).abs() < 1e-6);
    }

    #[test]
    fn the_box_scales_with_the_monitor() {
        let work = Size::new(3840.0, 2080.0);
        let chrome = Size::new(28.0, 210.0);
        let b = preview_box(Size::new(800.0, 600.0), work, 2.0, chrome);
        // 400 × 300 DIPs: under the minimum width, so 420 DIPs wide, 300 high.
        assert!(close(b, Size::new(840.0, 600.0)));
        let odd = preview_box(Size::new(800.0, 600.0), work, f64::NAN, chrome);
        assert!(close(odd, Size::new(800.0, 600.0)));
    }

    #[test]
    fn the_frame_fits_centred() {
        let r = fit_centered(Size::new(160.0, 90.0), Rect::new(10.0, 20.0, 420.0, 200.0));
        assert!((r.height - 200.0).abs() < 1e-9);
        assert!((r.width - 160.0 * 200.0 / 90.0).abs() < 1e-9);
        assert!((r.center().x - 220.0).abs() < 1e-9);
        assert_eq!(
            fit_centered(Size::new(0.0, 9.0), Rect::new(1.0, 2.0, 3.0, 4.0)),
            Rect::new(1.0, 2.0, 0.0, 0.0)
        );
    }

    #[test]
    fn stickers_start_within_60_percent_and_centred() {
        let r = sticker_frame(Size::new(1000.0, 500.0), Size::new(800.0, 600.0));
        assert_eq!(r, Rect::new(160.0, 180.0, 480.0, 240.0));
        let small = sticker_frame(Size::new(100.0, 50.0), Size::new(800.0, 600.0));
        assert_eq!(small, Rect::new(350.0, 275.0, 100.0, 50.0));
        let sliver = sticker_frame(Size::new(1000.0, 2.0), Size::new(800.0, 600.0));
        assert_eq!(sliver.height, STICKER_MIN_SIDE);
    }

    #[test]
    fn the_wheel_resizes_about_the_centre_with_a_floor() {
        let r = Rect::new(100.0, 100.0, 100.0, 50.0);
        let g = wheel_resized(r, true);
        assert!((g.width - 110.0).abs() < 1e-9);
        assert!((g.center().x - r.center().x).abs() < 1e-9);
        let s = wheel_resized(Rect::new(0.0, 0.0, 17.0, 16.0), false);
        assert_eq!((s.width, s.height), (STICKER_MIN_SIDE, STICKER_MIN_SIDE));
    }

    #[test]
    fn a_drag_draws_a_region_inside_the_frame() {
        let video = Size::new(200.0, 100.0);
        assert_eq!(
            drawn_region(Point::new(190.4, 10.0), Point::new(150.0, 40.6), video),
            Some(Rect::new(150.0, 10.0, 40.0, 31.0))
        );
        assert_eq!(
            drawn_region(Point::new(180.0, 10.0), Point::new(260.0, 50.0), video),
            Some(Rect::new(180.0, 10.0, 20.0, 40.0))
        );
        assert_eq!(
            drawn_region(Point::new(10.0, 10.0), Point::new(14.0, 50.0), video),
            None
        );
        assert_eq!(
            drawn_region(Point::new(300.0, 10.0), Point::new(400.0, 50.0), video),
            None
        );
    }

    #[test]
    fn crops_are_clamped_to_the_frame() {
        let video = Size::new(200.0, 100.0);
        assert_eq!(
            crop_region(Rect::new(-10.0, 90.0, 50.0, 30.0), video),
            Some(PixelRect::new(0, 90, 40, 10))
        );
        assert_eq!(crop_region(Rect::new(198.6, 0.0, 10.0, 10.0), video), None);
        assert_eq!(crop_region(Rect::new(500.0, 0.0, 10.0, 10.0), video), None);
        assert_eq!(
            crop_region(Rect::new(10.4, 10.6, 20.2, 20.4), video),
            Some(PixelRect::new(10, 11, 20, 20))
        );
    }

    #[test]
    fn custom_colours_skip_duplicates_and_drop_the_oldest() {
        let palette = [Color::BLACK];
        let red = Color::from_rgb(255, 0, 0);
        assert!(with_custom_color(&[], Color::BLACK, &palette).is_empty());
        let one = with_custom_color(&[], red, &palette);
        assert_eq!(one, vec![red]);
        assert_eq!(with_custom_color(&one, red, &palette), one);
        let full: Vec<Color> = (0..MAX_CUSTOM_COLORS as u8)
            .map(|i| Color::from_rgb(i, 1, 1))
            .collect();
        let more = with_custom_color(&full, red, &palette);
        assert_eq!(more.len(), MAX_CUSTOM_COLORS);
        assert_eq!(more[0], Color::from_rgb(1, 1, 1));
        assert_eq!(more[MAX_CUSTOM_COLORS - 1], red);
        assert!(without_custom_color(&more, red).iter().all(|c| *c != red));
    }

    #[test]
    fn custom_colours_parse_from_settings() {
        let hexes: Vec<String> = ["#FF112233", "nonsense", "#445566"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            parse_custom_colors(&hexes),
            vec![
                Color::from_rgb(0x11, 0x22, 0x33),
                Color::from_rgb(0x44, 0x55, 0x66)
            ]
        );
        let many: Vec<String> = (0..20).map(|_| "#000000".to_owned()).collect();
        assert_eq!(parse_custom_colors(&many).len(), MAX_CUSTOM_COLORS);
    }

    #[test]
    fn swatches_compare_and_recolour_ignoring_alpha() {
        let half_red = Color::from_argb(0x80, 255, 0, 0);
        assert!(same_rgb(half_red, Color::from_rgb(255, 0, 0)));
        assert_eq!(
            recolored(half_red, Color::from_rgb(0, 0, 255)),
            Color::from_argb(0x80, 0, 0, 255)
        );
    }

    #[test]
    fn the_layer_is_drawn_over_the_video() {
        let base = BgraImage::filled(2, 1, Color::from_rgb(200, 100, 0));
        let mut layer = BgraImage::new(2, 1);
        // Pixel 0 transparent, pixel 1 half-transparent white (premultiplied 128s).
        layer.pixels_mut()[4..8].copy_from_slice(&[128, 128, 128, 128]);
        let out = composite_over(&base, &layer);
        assert_eq!(&out.pixels()[0..4], &base.pixels()[0..4]);
        assert_eq!(&out.pixels()[4..8], &[128, 178, 228, 255]);
        let other = BgraImage::new(3, 3);
        assert_eq!(composite_over(&base, &other), base);
    }
}
