//! Drawing the overlay: the frozen screenshot with the captured pointer, the annotations with
//! the one being drawn, the dark mask around the lit area, its outline, handles and size, the
//! selected annotation's box and handles, the guide lines, the loupe and the toolbar.

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::AnnotationKind;
use screenpaste_core::editor::handle_geometry;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::Rect;
use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::settings::loc;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use super::editor::HandleKind;
use super::{Overlay, Phase, loupe};
use crate::gfx::annotations::Scene;
use crate::gfx::bitmap_of;
use crate::gfx::paint::{Font, Painter};

pub(super) const ACCENT: Color = Color::from_rgb(0x3D, 0xA9, 0xFC);
const MASK: Color = Color::from_argb(0x66, 0, 0, 0);
const CHIP: Color = Color::from_argb(0xCC, 0x1E, 0x1E, 0x1E);
const GUIDE: Color = Color::from_argb(0xB0, 0x3D, 0xA9, 0xFC);
const PREVIEW_FILL: Color = Color::from_argb(0x22, 0x3D, 0xA9, 0xFC);
const ERASER_FILL: Color = Color::from_argb(0x30, 0xFF, 0xFF, 0xFF);

pub(super) fn frame(o: &mut Overlay, p: &Painter, generation: u64) {
    let size = o.bounds();
    let bitmap = shot_bitmap(o, p, generation);
    if let Some(bmp) = &bitmap {
        p.bitmap(bmp, size, None, 1.0, false);
    }
    draw_cursor(o, p, generation);

    if let (Phase::Editing, Some(bmp)) = (o.phase, &bitmap) {
        draw_annotations(o, p, generation, bmp);
    }

    match lit_rect(o) {
        Some(lit) => {
            mask_around(p, &size, &lit);
            match o.phase {
                Phase::Editing => draw_region(o, p),
                Phase::Selecting if o.framing_rect().is_some() => {
                    p.stroke_rect(lit.inflate(0.75, 0.75), ACCENT, 1.5)
                }
                Phase::Selecting => p.dashed_rect_width(lit.inflate(-1.0, -1.0), ACCENT, 2.0),
            }
            size_chip(o, p, &lit, &size);
        }
        None => p.fill_rect(size, MASK),
    }

    if o.phase == Phase::Editing {
        draw_selected(o, p);
        draw_eraser_ring(o, p);
    }
    if o.phase == Phase::Selecting && o.guide_lines && o.loupe.visible {
        let (x, y) = (o.cursor.x.round(), o.cursor.y.round());
        p.fill_rect(Rect::new(0.0, y, size.width, 1.0), GUIDE);
        p.fill_rect(Rect::new(x, 0.0, 1.0, size.height), GUIDE);
    }
    if o.loupe.visible {
        if let Some(bmp) = &bitmap {
            loupe::draw(o, p, bmp);
        }
    }
    if !o.toolbar_hidden {
        if let Some(t) = &o.toolbar {
            t.draw(p);
        }
    }
}

/// The area lit: the region, the band being dragged, or what hovering detects.
fn lit_rect(o: &Overlay) -> Option<Rect> {
    match o.phase {
        Phase::Editing => Some(o.selection),
        Phase::Selecting => o.framing_rect().or(o.detect.rect),
    }
}

/// The region's outline and its 8 handles.
fn draw_region(o: &Overlay, p: &Painter) {
    let r = o.selection;
    p.stroke_rect(r.inflate(0.75, 0.75), ACCENT, 1.5);
    let handle = o.handle_size(r);
    for t in handle_geometry::place(r, handle, false) {
        let h = Rect::new(t.x, t.y, handle, handle);
        p.fill_rect(h, ACCENT);
        p.stroke_rect(h.inflate(-0.5, -0.5), Color::WHITE, 1.0);
    }
}

/// The annotations inside the region, the one being drawn, the open line strip, and the
/// text being typed with its box and caret.
fn draw_annotations(o: &mut Overlay, p: &Painter, generation: u64, bmp: &ID2D1Bitmap) {
    let shift = crate::win::modifiers().contains(ModifierKeys::SHIFT);
    // What the blurs and magnifiers sample, kept until the next edit.
    let sampled = o.sampled().map(|s| {
        let bitmap = match (&s.with_blur, &s.bitmap) {
            (Some(_), Some((g, b))) if *g == generation => Some(b.clone()),
            (Some(img), _) => bitmap_of(p.target(), img).ok().inspect(|b| {
                s.bitmap = Some((generation, b.clone()));
            }),
            (None, _) => None,
        };
        (s.below.clone(), bitmap, s.key())
    });
    let scene = Scene::bare(&o.shot, bmp);
    let sampling = sampled.as_ref().map(|(below, with_blur, key)| Scene {
        source: below,
        source_bitmap: bmp,
        magnify_bitmap: with_blur.as_ref(),
        source_key: *key,
    });
    p.push_clip(o.selection);
    o.cache.begin(generation);
    for a in &o.editor.doc.list {
        let samples = matches!(
            a.kind,
            AnnotationKind::Blur { .. } | AnnotationKind::Magnify { .. }
        );
        let scene = match &sampling {
            Some(s) if samples => s,
            _ => &scene,
        };
        o.cache.draw(p, scene, a);
    }
    match o.editor.frame_preview(shift) {
        Some(Ok(preview)) => o.cache.draw(p, &scene, &preview),
        Some(Err(frame)) => {
            p.fill_rect(frame, PREVIEW_FILL);
            p.dashed_rect(frame, ACCENT);
        }
        None => {}
    }
    if let Some(strip) = o.editor.strip_preview(shift) {
        o.cache.draw(p, &scene, &strip);
    }
    if let Some(t) = &o.editor.text {
        o.cache.draw(p, &scene, &t.annotation());
        p.stroke_rect(t.bounds().inflate(-0.5, -0.5), ACCENT, 1.0);
        let (at, height) = t.caret();
        p.fill_rect(
            Rect::new(at.x, at.y, (t.style.size / 24.0).clamp(1.0, 3.0), height),
            t.style.color.with_alpha(255),
        );
    }
    p.pop_clip();
    o.cache.retain(&o.editor.doc.list);
}

/// The selected annotation's dashed box and its handles.
fn draw_selected(o: &Overlay, p: &Painter) {
    let Some(a) = o.editor.selected_annotation() else {
        return;
    };
    p.dashed_rect(a.bounds().inflate(3.0, 3.0), ACCENT);
    if let AnnotationKind::Magnify { spec, .. } = &a.kind {
        p.dashed_rect(spec.source, ACCENT);
    }
    let size = o.handle_size(o.selection);
    for h in o.editor.handles(size) {
        match h.kind {
            HandleKind::Point => {
                p.fill_ellipse(h.rect, Color::WHITE);
                p.stroke_ellipse(h.rect.inflate(-1.0, -1.0), ACCENT, 2.0);
            }
            HandleKind::Box | HandleKind::Source => {
                p.fill_rect(h.rect, Color::WHITE);
                p.stroke_rect(h.rect.inflate(-1.0, -1.0), ACCENT, 2.0);
            }
        }
    }
}

/// The eraser's footprint under the pointer (chrome, never exported).
fn draw_eraser_ring(o: &Overlay, p: &Painter) {
    if o.editor.tool != ToolKind::Eraser || !o.selection.contains(o.cursor) {
        return;
    }
    if o.toolbar.as_ref().is_some_and(|t| t.contains(o.cursor)) {
        return;
    }
    let d = o.editor.defaults.eraser_width;
    let r = Rect::new(o.cursor.x - d / 2.0, o.cursor.y - d / 2.0, d, d);
    p.push_clip(o.selection);
    p.fill_ellipse(r, ERASER_FILL);
    p.stroke_ellipse(r, ACCENT, 1.5);
    p.pop_clip();
}

/// The captured pointer, when shown (part of the screenshot: under the mask and every
/// annotation).
fn draw_cursor(o: &mut Overlay, p: &Painter, generation: u64) {
    let Some(layer) = o.shown_cursor() else {
        return;
    };
    let bmp = match &o.cursor_bitmap {
        Some((g, bmp)) if *g == generation => Some(bmp.clone()),
        _ => bitmap_of(p.target(), &layer.image).ok().inspect(|bmp| {
            o.cursor_bitmap = Some((generation, bmp.clone()));
        }),
    };
    if let Some(bmp) = bmp {
        let at = Rect::new(
            layer.position.x,
            layer.position.y,
            f64::from(layer.image.width()),
            f64::from(layer.image.height()),
        );
        p.bitmap(&bmp, at, None, 1.0, false);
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

/// The "W × H" chip above the area's top-left corner (inside it when there is no room
/// above), with the detection mode while hovering or a passing note after it.
fn size_chip(o: &Overlay, p: &Painter, lit: &Rect, size: &Rect) {
    let mut text = format!("{} × {}", lit.width as i32, lit.height as i32);
    let note = match o.phase {
        Phase::Editing => o.size_note.clone(),
        Phase::Selecting if o.framing_rect().is_none() => Some(loc::t(match o.detect.mode {
            screenpaste_core::capture::detection_chooser::DetectMode::Window => "detect.window",
            screenpaste_core::capture::detection_chooser::DetectMode::Element => "detect.element",
        })),
        Phase::Selecting => None,
    };
    if let Some(note) = note {
        text = format!("{text} · {note}");
    }
    let s = o.scale_at(lit.top_left());
    let font = Font {
        family: "Consolas",
        size: 14.0 * s,
        bold: false,
        italic: false,
        strikethrough: false,
    };
    let text_size = crate::gfx::paint::measure_text(&text, &font);
    let (w, h) = (text_size.width + 16.0 * s, text_size.height + 6.0 * s);
    let mut y = lit.top() - 30.0 * s;
    if y < 2.0 {
        y = lit.top() + 4.0;
    }
    let x = lit.left().clamp(0.0, (size.width - w).max(0.0)).round();
    let r = Rect::new(x, y.round(), w, h);
    p.fill_rounded(r, 3.0 * s, CHIP);
    p.text_centered(&text, r, &font, Color::WHITE);
}
