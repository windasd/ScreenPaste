//! Painting the editor: the frame in its preview box with the annotations over it (blur
//! and mosaic regions blurring the video and the annotations under them, as the export
//! will), the drawing previews, the text being typed, the selection, then the timeline, the
//! hint line and the widgets.

use std::borrow::Cow;

use screenpaste_core::editor::annotation::{AnnotationKind, BlurSpec};
use screenpaste_core::editor::tool_kind::BlurKind;
use screenpaste_core::geom::{Matrix, PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::recording::editor::composite_over;
use screenpaste_core::rendering::blur;
use screenpaste_core::settings::loc;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::Editor;
use super::annotate::font_of;
use super::export_job::render_layer;
use super::layout::{HINT_FONT, Look};
use super::widgets::{self, Pointer};
use super::{Press, timeline};
use crate::gfx::annotations::Scene;
use crate::gfx::bitmap_of;
use crate::gfx::paint::{Font, Painter, measure_text};

/// The blurred regions as shown over the current frame, and what they were made from.
#[derive(Default)]
pub(super) struct BlurTiles {
    /// The frame serial, annotation revision and render target generation they match.
    key: Option<(u64, u64, u64)>,
    /// The annotations (no blurs) at the frame's size, by annotation revision.
    layer: Option<(u64, BgraImage)>,
    /// Each region's picture and where it goes (client px).
    tiles: Vec<(Rect, ID2D1Bitmap)>,
}

/// The frame as a bitmap of the render target, uploaded when it changed.
fn frame_bitmap(e: &mut Editor, p: &Painter, generation: u64) -> Option<ID2D1Bitmap> {
    let frame = e.frame.as_ref()?;
    if let Some((g, serial, bmp)) = &e.frame_bitmap {
        if *g == generation {
            if *serial == e.frame_serial {
                return Some(bmp.clone());
            }
            // SAFETY: GetPixelSize has no preconditions; the copy reads exactly one frame of
            // the size checked here.
            let reused = unsafe {
                let size = bmp.GetPixelSize();
                size.width == frame.width()
                    && size.height == frame.height()
                    && bmp
                        .CopyFromMemory(None, frame.pixels().as_ptr() as _, frame.stride() as u32)
                        .is_ok()
            };
            if reused {
                let bmp = bmp.clone();
                e.frame_bitmap = Some((generation, e.frame_serial, bmp.clone()));
                return Some(bmp);
            }
        }
    }
    let bmp = bitmap_of(p.target(), frame).ok()?;
    e.frame_bitmap = Some((generation, e.frame_serial, bmp.clone()));
    Some(bmp)
}

/// A blur's strength on the preview: the export's (ffmpeg `gblur` sigma, `pixelize` block,
/// in video px) at the preview's scale `k`. The blur code takes a Gaussian's WPF radius,
/// three sigmas.
fn preview_spec(spec: BlurSpec, k: f64) -> BlurSpec {
    let strength = match spec.kind {
        BlurKind::Gaussian => spec.strength * 3.0 * k,
        BlurKind::Mosaic => (spec.strength * k).max(2.0),
    };
    BlurSpec {
        kind: spec.kind,
        strength,
    }
}

/// Recompute the blurred regions when the frame, the annotations or the target changed.
fn refresh_blur_tiles(e: &mut Editor, p: &Painter, generation: u64) {
    let key = (e.frame_serial, e.annot.revision(), generation);
    if e.blur_tiles.key == Some(key) {
        return;
    }
    e.blur_tiles.key = Some(key);
    e.blur_tiles.tiles.clear();
    let blurs: Vec<(Rect, BlurSpec)> = e
        .annot
        .blurs()
        .filter_map(|a| match &a.kind {
            AnnotationKind::Blur { frame, spec } => Some((*frame, *spec)),
            _ => None,
        })
        .collect();
    if blurs.is_empty() {
        return;
    }
    let Some(frame) = e.frame.as_ref() else {
        return;
    };
    let k = e.geometry.video.width / e.clip.width.max(1) as f64;
    let revision = e.annot.revision();
    let overlay: Vec<_> = e.annot.overlay().cloned().collect();
    // What a region blurs: the video with the annotations on it (C# sampled `_contentStack`).
    let base: Cow<'_, BgraImage> = if overlay.is_empty() {
        Cow::Borrowed(frame)
    } else {
        let stale = e
            .blur_tiles
            .layer
            .as_ref()
            .is_none_or(|(r, l)| *r != revision || l.width() != frame.width());
        if stale {
            let layer = render_layer(
                &overlay,
                frame.width(),
                frame.height(),
                &Matrix::scaling(k, k),
            )
            .ok();
            e.blur_tiles.layer = layer.map(|l| (revision, l));
        }
        match &e.blur_tiles.layer {
            Some((_, layer)) => Cow::Owned(composite_over(frame, layer)),
            None => Cow::Borrowed(frame),
        }
    };
    let origin = e.geometry.video.top_left();
    let mut tiles = Vec::with_capacity(blurs.len());
    for (rect, spec) in blurs {
        let area = PixelRect::rounded(&rect.scale(k, k));
        if area.is_empty() || area.width < 1 || area.height < 1 {
            continue;
        }
        let image = blur::region(&base, area, preview_spec(spec, k));
        if let Ok(bmp) = bitmap_of(p.target(), &image) {
            let at = Rect::new(
                origin.x + area.x as f64,
                origin.y + area.y as f64,
                area.width as f64,
                area.height as f64,
            );
            tiles.push((at, bmp));
        }
    }
    e.blur_tiles.tiles = tiles;
}

/// Paint the whole window.
pub(super) fn paint(e: &mut Editor, p: &Painter, generation: u64) {
    let theme = e.theme;
    let g = e.geometry;
    let s = g.scale;

    // The preview box and the frame.
    p.fill_rect(g.preview, theme.video_back);
    p.stroke_rect(g.preview.inflate(-0.5, -0.5), theme.control_border, 1.0);
    let frame = frame_bitmap(e, p, generation);
    if let Some(bmp) = &frame {
        p.bitmap(bmp, g.video, None, 1.0, true);
    }
    refresh_blur_tiles(e, p, generation);

    p.push_clip(g.video);
    paint_annotations(e, p, generation, frame.as_ref());
    p.set_transform(&Matrix::IDENTITY);
    for (at, bmp) in &e.blur_tiles.tiles {
        p.bitmap(bmp, *at, None, 1.0, false);
    }
    paint_overlays(e, p);
    p.pop_clip();

    timeline::paint(p, g.timeline, &e.transport, &theme, s);

    // The hint line: the hovered widget's tip, else the keys (C# tooltips and `edit.hint`).
    let tip = e
        .hover
        .and_then(|i| e.widgets.get(i))
        .and_then(|w| w.tip.clone());
    let hint = tip.unwrap_or_else(|| loc::t("edit.hint"));
    p.text_at(
        &hint,
        g.hint.top_left(),
        &Font::ui(HINT_FONT * s),
        theme.dim_text(),
    );

    let pressed = match e.press {
        Some(Press::Widget(i)) => Some(i),
        _ => None,
    };
    for (i, w) in e.widgets.iter().enumerate() {
        if w.look == Look::FontCombo {
            continue;
        }
        let pointer = Pointer {
            hovered: e.hover == Some(i),
            pressed: pressed == Some(i) && e.hover == Some(i),
        };
        widgets::paint(p, w, &theme, s, pointer);
    }
}

/// The committed annotations (blurs aside) and the shape or line being drawn, in video px.
fn paint_annotations(e: &mut Editor, p: &Painter, generation: u64, frame: Option<&ID2D1Bitmap>) {
    let Some(frame_bmp) = frame else {
        // Annotations need a scene bitmap only for blurs and magnifiers, never drawn here;
        // until the first frame there is nothing to draw them over anyway.
        return;
    };
    let blank = BgraImage::new(1, 1);
    let source = e.frame.as_ref().unwrap_or(&blank);
    let scene = Scene::bare(source, frame_bmp);
    p.set_transform(&e.to_client());
    let overlay: Vec<_> = e.annot.overlay().cloned().collect();
    e.cache.retain(&overlay);
    e.cache.draw_all(p, generation, &scene, &overlay);
    let shift = crate::win::modifiers().contains(ModifierKeys::SHIFT);
    if let Some(preview) = e.annot.draw_preview(shift, &e.defaults) {
        e.cache.draw(p, &scene, &preview);
    }
    if let Some(text) = e.annot.text_preview(&e.defaults) {
        e.cache.draw(p, &scene, &text);
    }
}

/// The text box and caret, the region being dragged out, and the selection box, in client
/// px (one pixel wide whatever the preview's scale).
fn paint_overlays(e: &Editor, p: &Painter) {
    let accent = e.theme.accent;
    let to_client = e.to_client();
    if let Some(text) = e.annot.text_preview(&e.defaults) {
        let bounds = text.bounds().transform(&to_client).inflate(2.0, 1.0);
        p.stroke_rect(bounds.inflate(-0.5, -0.5), accent, 1.0);
        if let AnnotationKind::Text {
            origin,
            text,
            style,
            size,
        } = &text.kind
        {
            let lines = text.split('\n').count().max(1);
            let last = text.rsplit('\n').next().unwrap_or("");
            let line_h = size.height / lines as f64;
            let width = if last.is_empty() {
                0.0
            } else {
                measure_text(last, &font_of(style)).width
            };
            let top = Point::new(origin.x + width, origin.y + line_h * (lines - 1) as f64);
            let bottom = Point::new(top.x, top.y + line_h);
            p.line(
                to_client.transform(top),
                to_client.transform(bottom),
                style.color.with_alpha(0xFF),
                1.0,
            );
        }
    }
    if let Some(region) = e.annot.region_preview() {
        let r = region.transform(&to_client);
        p.fill_rect(r, accent.with_alpha(0x22));
        p.dashed_rect(r, accent);
    }
    if let Some(bounds) = e.annot.selected_bounds() {
        let r = bounds.inflate(3.0, 3.0).transform(&to_client);
        p.dashed_rect(r, accent);
    }
}
