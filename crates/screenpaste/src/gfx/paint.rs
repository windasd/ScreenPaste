//! A thin painter over a Direct2D render target: one recoloured brush, cached text formats
//! and stroke styles, and drawing calls in core geometry types. Errors from individual
//! draw calls are not reported by Direct2D until `EndDraw`, so these return nothing.

use std::cell::RefCell;
use std::collections::HashMap;

use screenpaste_core::color::Color;
use screenpaste_core::geom::{Matrix, Point, Rect, Size};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_CUSTOM, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    D2D1_STROKE_TRANSFORM_TYPE_NORMAL, ID2D1Bitmap, ID2D1Geometry, ID2D1PathGeometry,
    ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_HIT_TEST_METRICS,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{HSTRING, Result};
use windows_numerics::Vector2;

use super::{color_f, d2d, dwrite, matrix_f, point_f, rect_f};

/// A text format's identity for the cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FormatKey {
    font: String,
    size_milli: u32,
    bold: bool,
    italic: bool,
    centered: bool,
}

/// How a run of text looks.
#[derive(Debug, Clone, PartialEq)]
pub struct Font<'a> {
    pub family: &'a str,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

impl<'a> Font<'a> {
    pub fn ui(size: f64) -> Font<'static> {
        Font {
            family: "Segoe UI",
            size,
            bold: false,
            italic: false,
            strikethrough: false,
        }
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

thread_local! {
    static FORMATS: RefCell<HashMap<FormatKey, IDWriteTextFormat>> = RefCell::new(HashMap::new());
}

fn text_format(font: &Font<'_>, centered: bool) -> Result<IDWriteTextFormat> {
    let key = FormatKey {
        font: font.family.to_owned(),
        size_milli: (font.size.max(1.0) * 1000.0) as u32,
        bold: font.bold,
        italic: font.italic,
        centered,
    };
    if let Some(f) = FORMATS.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(f);
    }
    // SAFETY: plain DirectWrite factory calls.
    let format = unsafe {
        let f = dwrite()?.CreateTextFormat(
            &HSTRING::from(font.family),
            None,
            if font.bold {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            if font.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            },
            DWRITE_FONT_STRETCH_NORMAL,
            font.size.max(1.0) as f32,
            &HSTRING::from("en-us"),
        )?;
        if centered {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        } else {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        }
        f
    };
    FORMATS.with(|c| c.borrow_mut().insert(key, format.clone()));
    Ok(format)
}

/// A laid-out block of text (wrapping only at line breaks), with its size.
pub fn layout_text(text: &str, font: &Font<'_>) -> Result<(IDWriteTextLayout, Size)> {
    let format = text_format(font, false)?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: plain DirectWrite calls; `wide` outlives CreateTextLayout, which copies it.
    unsafe {
        let layout = dwrite()?.CreateTextLayout(&wide, &format, 100_000.0, 100_000.0)?;
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        if font.strikethrough && !wide.is_empty() {
            layout.SetStrikethrough(
                true,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                },
            )?;
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        Ok((
            layout,
            Size::new(m.widthIncludingTrailingWhitespace as f64, m.height as f64),
        ))
    }
}

/// The size of `text` in `font`.
pub fn measure_text(text: &str, font: &Font<'_>) -> Size {
    layout_text(text, font).map(|(_, s)| s).unwrap_or_default()
}

/// Where a caret before UTF-16 index `index` of `text` (laid out in `font`) sits: its top
/// relative to the layout's top-left, and the line's height.
pub fn caret_position(text: &str, font: &Font<'_>, index: usize) -> (Point, f64) {
    let fallback = (Point::new(0.0, 0.0), font.size * 1.33);
    let Ok((layout, _)) = layout_text(text, font) else {
        return fallback;
    };
    let (mut x, mut y) = (0f32, 0f32);
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    // SAFETY: out pointers to locals; the layout lives for the call.
    let ok = unsafe {
        layout
            .HitTestTextPosition(index as u32, false, &mut x, &mut y, &mut m)
            .is_ok()
    };
    if !ok {
        return fallback;
    }
    (Point::new(x as f64, m.top as f64), m.height as f64)
}

/// The family names of the installed fonts, sorted case-insensitively (the text tool's font
/// list).
pub fn system_font_families() -> Vec<String> {
    let mut names = Vec::new();
    // SAFETY: plain DirectWrite enumeration; every string buffer is sized from its length.
    unsafe {
        let Ok(factory) = dwrite() else {
            return names;
        };
        let mut collection = None;
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return names;
        }
        let Some(collection) = collection else {
            return names;
        };
        for i in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(i) else {
                continue;
            };
            let Ok(list) = family.GetFamilyNames() else {
                continue;
            };
            let mut index = 0u32;
            let mut exists = windows::core::BOOL(0);
            let _ = list.FindLocaleName(&HSTRING::from("en-us"), &mut index, &mut exists);
            if !exists.as_bool() {
                index = 0;
            }
            let Ok(len) = list.GetStringLength(index) else {
                continue;
            };
            let mut buf = vec![0u16; len as usize + 1];
            if list.GetString(index, &mut buf).is_ok() {
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// Drawing helpers over one render target.
pub struct Painter {
    rt: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    dash: RefCell<Option<ID2D1StrokeStyle>>,
    round: RefCell<Option<ID2D1StrokeStyle>>,
}

impl Painter {
    pub fn new(rt: &ID2D1RenderTarget) -> Result<Painter> {
        // SAFETY: creating a brush on a live render target.
        let brush = unsafe { rt.CreateSolidColorBrush(&color_f(Color::BLACK), None)? };
        Ok(Painter {
            rt: rt.clone(),
            brush,
            dash: RefCell::new(None),
            round: RefCell::new(None),
        })
    }

    pub fn target(&self) -> &ID2D1RenderTarget {
        &self.rt
    }

    fn brush(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: recolouring our own brush.
        unsafe { self.brush.SetColor(&color_f(c)) };
        &self.brush
    }

    fn stroke_style(
        &self,
        cell: &RefCell<Option<ID2D1StrokeStyle>>,
        dashed: bool,
    ) -> Option<ID2D1StrokeStyle> {
        if let Some(s) = cell.borrow().as_ref() {
            return Some(s.clone());
        }
        let props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: if dashed {
                D2D1_CAP_STYLE_FLAT
            } else {
                D2D1_CAP_STYLE_ROUND
            },
            endCap: if dashed {
                D2D1_CAP_STYLE_FLAT
            } else {
                D2D1_CAP_STYLE_ROUND
            },
            dashCap: D2D1_CAP_STYLE_FLAT,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            dashStyle: if dashed {
                D2D1_DASH_STYLE_CUSTOM
            } else {
                Default::default()
            },
            dashOffset: 0.0,
            transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
        };
        let dashes = [4.0f32, 4.0];
        // SAFETY: plain factory call with valid properties.
        let style = unsafe {
            d2d()
                .ok()?
                .CreateStrokeStyle(&props, if dashed { Some(&dashes) } else { None })
                .ok()?
        };
        *cell.borrow_mut() = Some(style.clone().into());
        Some(style.into())
    }

    /// Round caps and joins (ink, lines).
    pub fn round_style(&self) -> Option<ID2D1StrokeStyle> {
        self.stroke_style(&self.round, false)
    }

    pub fn clear(&self, c: Color) {
        // SAFETY: drawing between BeginDraw and EndDraw (the caller's frame).
        unsafe { self.rt.Clear(Some(&color_f(c))) }
    }

    pub fn fill_rect(&self, r: Rect, c: Color) {
        if r.is_empty() {
            return;
        }
        // SAFETY: as above.
        unsafe { self.rt.FillRectangle(&rect_f(r), self.brush(c)) }
    }

    pub fn stroke_rect(&self, r: Rect, c: Color, width: f64) {
        if r.is_empty() {
            return;
        }
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawRectangle(&rect_f(r), self.brush(c), width as f32, None)
        }
    }

    /// A 1px dashed outline (marching ants style), drawn on pixel centres.
    pub fn dashed_rect(&self, r: Rect, c: Color) {
        let style = self.stroke_style(&self.dash, true);
        let r = Rect::new(
            r.x + 0.5,
            r.y + 0.5,
            (r.width - 1.0).max(0.0),
            (r.height - 1.0).max(0.0),
        );
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawRectangle(&rect_f(r), self.brush(c), 1.0, style.as_ref())
        }
    }

    /// A dashed outline `width` px wide, drawn inside `r` (the dashes scale with the width).
    pub fn dashed_rect_width(&self, r: Rect, c: Color, width: f64) {
        let style = self.stroke_style(&self.dash, true);
        let half = width / 2.0;
        let r = r.inflate(-half, -half);
        if r.is_empty() {
            return;
        }
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawRectangle(&rect_f(r), self.brush(c), width as f32, style.as_ref())
        }
    }

    pub fn fill_rounded(&self, r: Rect, radius: f64, c: Color) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect_f(r),
            radiusX: radius as f32,
            radiusY: radius as f32,
        };
        // SAFETY: as above.
        unsafe { self.rt.FillRoundedRectangle(&rr, self.brush(c)) }
    }

    pub fn stroke_rounded(&self, r: Rect, radius: f64, c: Color, width: f64) {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect_f(r),
            radiusX: radius as f32,
            radiusY: radius as f32,
        };
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawRoundedRectangle(&rr, self.brush(c), width as f32, None)
        }
    }

    fn ellipse_of(r: Rect) -> D2D1_ELLIPSE {
        let c = r.center();
        D2D1_ELLIPSE {
            point: point_f(c),
            radiusX: (r.width / 2.0) as f32,
            radiusY: (r.height / 2.0) as f32,
        }
    }

    pub fn fill_ellipse(&self, r: Rect, c: Color) {
        // SAFETY: as above.
        unsafe { self.rt.FillEllipse(&Self::ellipse_of(r), self.brush(c)) }
    }

    pub fn stroke_ellipse(&self, r: Rect, c: Color, width: f64) {
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawEllipse(&Self::ellipse_of(r), self.brush(c), width as f32, None)
        }
    }

    pub fn line(&self, a: Point, b: Point, c: Color, width: f64) {
        let style = self.round_style();
        // SAFETY: as above.
        unsafe {
            self.rt.DrawLine(
                point_f(a),
                point_f(b),
                self.brush(c),
                width as f32,
                style.as_ref(),
            )
        }
    }

    pub fn fill_geometry(&self, g: &ID2D1Geometry, c: Color) {
        // SAFETY: as above.
        unsafe { self.rt.FillGeometry(g, self.brush(c), None) }
    }

    pub fn stroke_geometry(&self, g: &ID2D1Geometry, c: Color, width: f64) {
        let style = self.round_style();
        // SAFETY: as above.
        unsafe {
            self.rt
                .DrawGeometry(g, self.brush(c), width as f32, style.as_ref())
        }
    }

    /// Draw a bitmap into `dest`, from `src` (whole bitmap when `None`), smooth or with
    /// hard pixel edges.
    pub fn bitmap(
        &self,
        bmp: &ID2D1Bitmap,
        dest: Rect,
        src: Option<Rect>,
        opacity: f64,
        smooth: bool,
    ) {
        let src = src.map(rect_f);
        let mode = if smooth {
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
        } else {
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        };
        // SAFETY: as above; the rect pointers live for the call.
        unsafe {
            self.rt.DrawBitmap(
                bmp,
                Some(&rect_f(dest)),
                opacity as f32,
                mode,
                src.as_ref().map(|r| r as *const _),
            )
        }
    }

    /// Text centred in `rect`.
    pub fn text_centered(&self, text: &str, rect: Rect, font: &Font<'_>, c: Color) {
        let Ok(format) = text_format(font, true) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: as above; `wide` lives for the call.
        unsafe {
            self.rt.DrawText(
                &wide,
                &format,
                &rect_f(rect),
                self.brush(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                Default::default(),
            )
        }
    }

    /// A laid-out text block with its top-left at `origin`.
    pub fn text_layout(&self, layout: &IDWriteTextLayout, origin: Point, c: Color) {
        // SAFETY: as above.
        unsafe {
            self.rt.DrawTextLayout(
                Vector2 {
                    x: origin.x as f32,
                    y: origin.y as f32,
                },
                layout,
                self.brush(c),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            )
        }
    }

    /// Text with its top-left at `origin`.
    pub fn text_at(&self, text: &str, origin: Point, font: &Font<'_>, c: Color) {
        if let Ok((layout, _)) = layout_text(text, font) {
            self.text_layout(&layout, origin, c);
        }
    }

    pub fn push_clip(&self, r: Rect) {
        // SAFETY: as above; popped by pop_clip.
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
        }
    }

    pub fn pop_clip(&self) {
        // SAFETY: pairs with push_clip.
        unsafe { self.rt.PopAxisAlignedClip() }
    }

    pub fn set_transform(&self, m: &Matrix) {
        // SAFETY: as above.
        unsafe { self.rt.SetTransform(&matrix_f(m)) }
    }
}

/// A filled or open path through `points`; `None` for fewer than two points.
pub fn polygon(points: &[Point], closed: bool) -> Option<ID2D1PathGeometry> {
    if points.len() < 2 {
        return None;
    }
    // SAFETY: the sink is closed before the geometry is used.
    unsafe {
        let geometry = d2d().ok()?.CreatePathGeometry().ok()?;
        let sink = geometry.Open().ok()?;
        sink.BeginFigure(point_f(points[0]), D2D1_FIGURE_BEGIN_FILLED);
        for p in &points[1..] {
            sink.AddLine(point_f(*p));
        }
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close().ok()?;
        Some(geometry.into())
    }
}

/// A smooth open curve through `points` (Catmull-Rom as Béziers), like WPF ink with
/// FitToCurve; `None` for no points.
pub fn smooth_curve(points: &[Point]) -> Option<ID2D1PathGeometry> {
    use windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT;
    if points.is_empty() {
        return None;
    }
    // SAFETY: the sink is closed before the geometry is used.
    unsafe {
        let geometry = d2d().ok()?.CreatePathGeometry().ok()?;
        let sink = geometry.Open().ok()?;
        sink.BeginFigure(point_f(points[0]), D2D1_FIGURE_BEGIN_FILLED);
        if points.len() == 1 {
            sink.AddLine(point_f(points[0]));
        } else {
            for i in 0..points.len() - 1 {
                let p0 = points[i.saturating_sub(1)];
                let p1 = points[i];
                let p2 = points[i + 1];
                let p3 = points[(i + 2).min(points.len() - 1)];
                let c1 = Point::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
                let c2 = Point::new(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point_f(c1),
                    point2: point_f(c2),
                    point3: point_f(p2),
                });
            }
        }
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close().ok()?;
        Some(geometry.into())
    }
}
