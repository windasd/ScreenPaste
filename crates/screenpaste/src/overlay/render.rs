//! Drawing the overlay: the frozen screenshot, the dark mask around the lit area, its
//! outline, handles and size, the annotations with the one being drawn, the toolbar, and
//! the loupe that follows the cursor while framing.

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::AnnotationKind;
use screenpaste_core::editor::color_format::{self, ColorFormatKind};
use screenpaste_core::editor::handle_geometry;
use screenpaste_core::geom::{Point, Rect};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::editor::index_of;
use super::{Overlay, Phase};
use crate::gfx::annotations::Scene;
use crate::gfx::bitmap_of;
use crate::gfx::paint::{Font, Painter};
use crate::win::screen;

pub(super) const ACCENT: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);
const MASK: Color = Color::from_argb(0x66, 0, 0, 0);
const LABEL_BACK: Color = Color::from_argb(0xCC, 0x1E, 0x1E, 0x1E);
const CROSS: Color = Color::from_argb(0x50, 0x3D, 0xA9, 0xFC);

/// The loupe shows 30×22 source pixels at 6x (C# MagSrcW / MagSrcH / MagZoom).
const MAG_SRC_W: i32 = 30;
const MAG_SRC_H: i32 = 22;
const MAG_ZOOM: f64 = 6.0;
const MAG_INFO_W: f64 = 182.0;
const MAG_INFO_H: f64 = 46.0;

pub(super) fn frame(o: &mut Overlay, p: &Painter, generation: u64) {
    let size = Rect::new(0.0, 0.0, o.screen.width as f64, o.screen.height as f64);
    let bitmap = shot_bitmap(o, p, generation);
    if let Some(bmp) = &bitmap {
        p.bitmap(bmp, size, None, 1.0, false);
    }

    if let (Phase::Editing { selection }, Some(bmp)) = (&o.phase, &bitmap) {
        let selection = *selection;
        draw_annotations(o, p, generation, bmp, selection);
    }

    match o.lit_rect() {
        Some(lit) => {
            mask_around(p, &size, &lit);
            match &o.phase {
                Phase::Editing { selection } => {
                    p.stroke_rect(selection.inflate(0.75, 0.75), ACCENT, 1.5);
                    let handle = o.handle_size(*selection);
                    for t in handle_geometry::place(*selection, handle, false) {
                        let r = Rect::new(t.x, t.y, handle, handle);
                        p.fill_rect(r, Color::WHITE);
                        p.stroke_rect(r.inflate(-0.5, -0.5), ACCENT, 1.0);
                    }
                }
                Phase::Selecting {
                    drag_start: Some(_),
                    ..
                } => p.stroke_rect(lit.inflate(0.75, 0.75), ACCENT, 1.5),
                Phase::Selecting { .. } => p.stroke_rect(lit.inflate(-1.0, -1.0), ACCENT, 2.0),
            }
            size_label(p, &lit, &size);
        }
        None => p.fill_rect(size, MASK),
    }

    if let Some(t) = &o.toolbar {
        t.draw(p, &o.toolbar_state());
    }

    if matches!(o.phase, Phase::Selecting { .. }) {
        if let Some(bmp) = &bitmap {
            loupe(o, p, bmp);
        }
    }
}

/// The annotations inside the region, the one being framed or inked, the text being typed
/// with its caret, and the selected annotation's box.
fn draw_annotations(
    o: &mut Overlay,
    p: &Painter,
    generation: u64,
    bmp: &ID2D1Bitmap,
    selection: Rect,
) {
    let shift = crate::win::modifiers().contains(screenpaste_core::input::key::ModifierKeys::SHIFT);
    let scene = Scene {
        source: &o.shot,
        source_bitmap: bmp,
    };
    p.push_clip(selection);
    o.cache
        .draw_all(p, generation, &scene, &o.editor.annotations);
    if let Some(preview) = o.editor.preview(shift) {
        o.cache.draw(p, &scene, &preview);
    }
    if let Some(text) = o.editor.text_preview() {
        o.cache.draw(p, &scene, &text);
        if let AnnotationKind::Text {
            origin,
            size,
            style,
            ..
        } = &text.kind
        {
            let caret_x = origin.x
                + if o.editor.text.as_ref().is_some_and(|t| t.text.is_empty()) {
                    0.0
                } else {
                    size.width
                };
            let line_h = style.size * 1.33;
            let caret_y = origin.y + (size.height - line_h).max(0.0);
            p.fill_rect(
                Rect::new(caret_x, caret_y, 1.5, line_h),
                style.color.with_alpha(255),
            );
            p.dashed_rect(
                Rect::new(
                    origin.x - 3.0,
                    origin.y - 2.0,
                    size.width + 6.0,
                    size.height + 4.0,
                ),
                ACCENT,
            );
        }
    }
    p.pop_clip();
    o.cache.retain(&o.editor.annotations);

    if let Some(i) = o
        .editor
        .selected
        .and_then(|id| index_of(&o.editor.annotations, id))
    {
        let b = o.editor.annotations[i].bounds().inflate(3.0, 3.0);
        p.dashed_rect(b, ACCENT);
    }
}

/// The screenshot as a bitmap of the current render target, uploaded once per target.
fn shot_bitmap(o: &mut Overlay, p: &Painter, generation: u64) -> Option<ID2D1Bitmap> {
    if let Some((g, bmp)) = &o.shot_bitmap {
        if *g == generation {
            return Some(bmp.clone());
        }
    }
    let bmp = bitmap_of(p.target(), &o.shot).ok()?;
    o.shot_bitmap = Some((generation, bmp.clone()));
    Some(bmp)
}

/// Darken everything but `lit`.
fn mask_around(p: &Painter, size: &Rect, lit: &Rect) {
    let l = lit.intersect(size);
    if l.is_empty() {
        p.fill_rect(*size, MASK);
        return;
    }
    p.fill_rect(Rect::new(0.0, 0.0, size.width, l.top()), MASK);
    p.fill_rect(
        Rect::new(0.0, l.bottom(), size.width, size.height - l.bottom()),
        MASK,
    );
    p.fill_rect(Rect::new(0.0, l.top(), l.left(), l.height), MASK);
    p.fill_rect(
        Rect::new(l.right(), l.top(), size.width - l.right(), l.height),
        MASK,
    );
}

/// "W × H" above the area's top-left corner, or inside it when there is no room above.
fn size_label(p: &Painter, lit: &Rect, size: &Rect) {
    let text = format!("{} × {}", lit.width.round(), lit.height.round());
    let font = Font::ui(12.0);
    let text_size = crate::gfx::paint::measure_text(&text, &font);
    let (w, h) = (text_size.width + 16.0, text_size.height + 6.0);
    let y = if lit.top() - h - 4.0 >= 0.0 {
        lit.top() - h - 4.0
    } else {
        lit.top() + 4.0
    };
    let x = lit.left().clamp(0.0, (size.width - w).max(0.0));
    let r = Rect::new(x, y, w, h);
    p.fill_rounded(r, 3.0, LABEL_BACK);
    p.text_centered(&text, r, &font, Color::WHITE);
}

/// The magnified pixels around the cursor, its position and colour.
fn loupe(o: &Overlay, p: &Painter, bmp: &ID2D1Bitmap) {
    let (cx, cy) = (o.cursor.x.floor() as i32, o.cursor.y.floor() as i32);
    let mag_w = MAG_SRC_W as f64 * MAG_ZOOM;
    let mag_h = MAG_SRC_H as f64 * MAG_ZOOM;
    let total_h = mag_h + MAG_INFO_H;

    // Beside the cursor, flipped to stay on the cursor's monitor.
    let monitor = screen::monitor_at(cx + o.screen.x, cy + o.screen.y).bounds;
    let mon = Rect::new(
        (monitor.x - o.screen.x) as f64,
        (monitor.y - o.screen.y) as f64,
        monitor.width as f64,
        monitor.height as f64,
    );
    let gap = 20.0;
    let mut x = o.cursor.x + gap;
    let mut y = o.cursor.y + gap;
    if x + MAG_INFO_W > mon.right() {
        x = o.cursor.x - gap - MAG_INFO_W;
    }
    if y + total_h > mon.bottom() {
        y = o.cursor.y - gap - total_h;
    }
    let view = Rect::new(x + (MAG_INFO_W - mag_w) / 2.0, y, mag_w, mag_h);

    p.fill_rect(view, Color::BLACK);
    let src = Rect::new(
        (cx - MAG_SRC_W / 2) as f64,
        (cy - MAG_SRC_H / 2) as f64,
        MAG_SRC_W as f64,
        MAG_SRC_H as f64,
    );
    p.push_clip(view);
    p.bitmap(bmp, view, Some(src), 1.0, false);
    p.pop_clip();

    // Crosshair through the centre pixel.
    let px = view.x + (MAG_SRC_W / 2) as f64 * MAG_ZOOM;
    let py = view.y + (MAG_SRC_H / 2) as f64 * MAG_ZOOM;
    p.fill_rect(Rect::new(px, view.y, MAG_ZOOM, view.height), CROSS);
    p.fill_rect(Rect::new(view.x, py, view.width, MAG_ZOOM), CROSS);
    p.stroke_rect(Rect::new(px, py, MAG_ZOOM, MAG_ZOOM), Color::WHITE, 1.0);
    p.stroke_rect(view.inflate(0.5, 0.5), Color::WHITE, 1.0);

    let info = Rect::new(x, view.bottom(), MAG_INFO_W, MAG_INFO_H);
    p.fill_rect(info, LABEL_BACK);
    let font = Font::ui(12.0);
    let pos = format!("({}, {})", cx + o.screen.x, cy + o.screen.y);
    p.text_at(
        &pos,
        Point::new(info.x + 8.0, info.y + 5.0),
        &font,
        Color::WHITE,
    );
    if let Some(c) = o.shot.pixel(cx, cy) {
        let swatch = Rect::new(info.x + 8.0, info.y + 26.0, 12.0, 12.0);
        p.fill_rect(swatch, c);
        p.stroke_rect(swatch, Color::from_argb(0x66, 255, 255, 255), 1.0);
        let text = color_format::format(c, ColorFormatKind::Hex);
        p.text_at(
            &text,
            Point::new(info.x + 26.0, info.y + 23.0),
            &font,
            Color::WHITE,
        );
    }
}
