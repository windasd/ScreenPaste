//! Editing an annotation's look after it was drawn, from the toolbar and the keys (C#
//! `CaptureOverlayWindow.Restyle.cs` and the width / colour parts of `.Tools.cs`). Selecting
//! an annotation shows its tool's options holding its own values ([`Editor::editing_tool`]);
//! changing them restyles it, one undo step per slider drag, held key or run of wheel notches,
//! and makes them the tool's too, so what is drawn next looks alike and the next capture starts
//! with them. With nothing selected the options are the tool's.

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::{
    BlurSpec, LineStyle, MagnifySpec, NumberMarkerSpec, ShapeStyle, StrokeStyle, TextStyle,
};
use screenpaste_core::editor::annotation_styles as styles;
use screenpaste_core::editor::number_marker;
use screenpaste_core::editor::pen_size_step;
use screenpaste_core::editor::tool_kind::{BlurKind, ToolKind};
use screenpaste_core::editor::tool_shortcuts;
use screenpaste_core::geom::Rect;
use screenpaste_core::rendering::magnify_geometry::{self, MAX_ZOOM, MIN_ZOOM};

use super::Editor;
use super::text::measured;

/// One wheel notch on a selected magnifier.
const MAGNIFY_WHEEL_ZOOM_STEP: f64 = 0.5;

/// What a width step changed, for the size chip: the label's Loc key and the new value.
pub(in crate::overlay) struct WidthNote {
    pub label_key: &'static str,
    pub value: f64,
}

impl Editor {
    /// The tool whose options the toolbar shows: the selected annotation's, else the active
    /// tool's (a sticker has none to show).
    pub fn editing_tool(&self) -> ToolKind {
        match self.selected_annotation().and_then(|a| a.tool()) {
            Some(kind) if kind != ToolKind::Sticker => kind,
            _ => self.tool,
        }
    }

    // ------------------------------------------------------------------ pens ---

    pub fn stroke_style(&self, highlighter: bool) -> StrokeStyle {
        let d = &self.defaults;
        let (color, width, opacity) = if highlighter {
            (
                d.highlighter_color,
                d.highlighter_width,
                d.highlighter_opacity,
            )
        } else {
            (d.pen_color, d.pen_width, d.pen_opacity)
        };
        StrokeStyle {
            color: color.with_alpha(255).with_opacity(opacity),
            width,
            highlighter,
        }
    }

    /// The pen's (or highlighter's) opacity, 0.1..=1.
    pub fn pen_opacity(&self) -> f64 {
        if self.tool == ToolKind::Highlighter {
            self.defaults.highlighter_opacity
        } else {
            self.defaults.pen_opacity
        }
    }

    pub fn set_pen_opacity(&mut self, opacity: f64) {
        let o = opacity.clamp(pen_size_step::OPACITY_RANGE.min, 1.0);
        if self.tool == ToolKind::Highlighter {
            self.defaults.highlighter_opacity = o;
        } else {
            self.defaults.pen_opacity = o;
        }
    }

    // ---------------------------------------------------------------- shapes ---

    pub fn tool_shape_style(&self) -> ShapeStyle {
        let d = &self.defaults;
        ShapeStyle {
            kind: d.shape_kind,
            filled: d.shape_filled,
            color: d.shape_color,
            width: d.shape_width,
        }
    }

    pub fn current_shape_style(&self) -> ShapeStyle {
        self.selected_annotation()
            .and_then(styles::shape_style_of)
            .unwrap_or_else(|| self.tool_shape_style())
    }

    pub fn change_shape(&mut self, change: impl FnOnce(ShapeStyle) -> ShapeStyle) {
        let next = change(self.current_shape_style());
        if let Some(a) = self
            .selected_annotation()
            .filter(|a| styles::shape_style_of(a).is_some())
        {
            let after = styles::with_shape_style(a, next);
            self.restyle(after);
        }
        let d = &mut self.defaults;
        d.shape_kind = next.kind;
        d.shape_filled = next.filled;
        d.shape_color = next.color;
        d.shape_width = next.width;
    }

    // ----------------------------------------------------------------- lines ---

    pub fn tool_line_style(&self) -> LineStyle {
        let d = &self.defaults;
        LineStyle {
            color: d.line_color,
            width: d.line_width,
            arrow_start: d.line_arrow_start,
            arrow_end: d.line_arrow_end,
        }
    }

    pub fn current_line_style(&self) -> LineStyle {
        self.selected_annotation()
            .and_then(styles::line_style_of)
            .unwrap_or_else(|| self.tool_line_style())
    }

    pub fn change_line(&mut self, change: impl FnOnce(LineStyle) -> LineStyle) {
        let next = change(self.current_line_style());
        if let Some(a) = self
            .selected_annotation()
            .filter(|a| styles::line_style_of(a).is_some())
        {
            let after = styles::with_line_style(a, next);
            self.restyle(after);
        }
        let d = &mut self.defaults;
        d.line_color = next.color;
        d.line_width = next.width;
        d.line_arrow_start = next.arrow_start;
        d.line_arrow_end = next.arrow_end;
    }

    // ------------------------------------------------------------------ text ---

    pub fn tool_text_style(&self) -> TextStyle {
        let d = &self.defaults;
        TextStyle {
            font: d.text_font.clone(),
            size: d.text_size,
            color: d.text_color,
            bold: d.text_bold,
            italic: d.text_italic,
            strikethrough: d.text_strikethrough,
        }
    }

    /// The text the options edit: the one being typed, else the selected one.
    pub fn current_text_style(&self) -> TextStyle {
        if let Some(t) = &self.text {
            return t.style.clone();
        }
        self.selected_annotation()
            .and_then(styles::text_style_of)
            .unwrap_or_else(|| self.tool_text_style())
    }

    pub fn change_text(&mut self, change: impl FnOnce(TextStyle) -> TextStyle) {
        let next = change(self.current_text_style());
        if let Some(t) = &mut self.text {
            t.style = next.clone(); // recorded with the text when it is done
        } else if let Some(a) = self
            .selected_annotation()
            .filter(|a| styles::text_style_of(a).is_some())
        {
            let after = measured(styles::with_text_style(a, next.clone()));
            self.restyle(after);
        }
        let d = &mut self.defaults;
        d.text_font = next.font;
        d.text_size = next.size;
        d.text_color = next.color;
        d.text_bold = next.bold;
        d.text_italic = next.italic;
        d.text_strikethrough = next.strikethrough;
    }

    // ------------------------------------------------------------------ blur ---

    pub fn tool_blur_spec(&self) -> BlurSpec {
        let d = &self.defaults;
        BlurSpec {
            kind: d.blur_kind,
            strength: strength_of(d.blur_kind, d.gaussian_strength, d.mosaic_strength),
        }
    }

    pub fn current_blur_spec(&self) -> BlurSpec {
        self.selected_annotation()
            .and_then(styles::blur_spec_of)
            .unwrap_or_else(|| self.tool_blur_spec())
    }

    pub fn change_blur(&mut self, change: impl FnOnce(BlurSpec) -> BlurSpec) {
        let next = change(self.current_blur_spec());
        if let Some(a) = self
            .selected_annotation()
            .filter(|a| styles::blur_spec_of(a).is_some())
        {
            let after = styles::with_blur_spec(a, next);
            self.restyle(after);
        }
        let d = &mut self.defaults;
        d.blur_kind = next.kind;
        match next.kind {
            BlurKind::Gaussian => d.gaussian_strength = next.strength,
            BlurKind::Mosaic => d.mosaic_strength = next.strength,
        }
    }

    /// Another blur kind, with that kind's own strength (each kind keeps one).
    pub fn change_blur_kind(&mut self, kind: BlurKind) {
        let (g, m) = (
            self.defaults.gaussian_strength,
            self.defaults.mosaic_strength,
        );
        self.change_blur(|s| {
            if s.kind == kind {
                s
            } else {
                BlurSpec {
                    kind,
                    strength: strength_of(kind, g, m),
                }
            }
        });
    }

    // --------------------------------------------------------- number markers ---

    pub fn current_number_spec(&self) -> NumberMarkerSpec {
        self.selected_annotation()
            .and_then(number_marker::spec_of)
            .unwrap_or(NumberMarkerSpec {
                number: self.doc.numbers.next(),
                diameter: self.defaults.number_size,
                fill: self.defaults.shape_color,
            })
    }

    pub fn change_number(&mut self, change: impl FnOnce(NumberMarkerSpec) -> NumberMarkerSpec) {
        let next = change(self.current_number_spec());
        if let Some(a) = self
            .selected_annotation()
            .filter(|a| number_marker::spec_of(a).is_some())
        {
            let after = number_marker::with_spec(a, next);
            self.restyle(after);
        }
        self.defaults.number_size = next.diameter;
        self.defaults.shape_color = next.fill; // markers are drawn in the shape colour
    }

    // ------------------------------------------------------------- magnifiers ---

    /// The magnifier tool's look over `source`.
    pub fn tool_magnify_spec(&self, source: Rect) -> MagnifySpec {
        let d = &self.defaults;
        MagnifySpec {
            source,
            shape: d.magnify_shape,
            zoom: d.magnify_zoom,
            border_thickness: d.magnify_border_width,
            border_color: d.magnify_border_color,
            connector: d.magnify_connector,
            shadow: d.magnify_shadow,
            smooth: d.magnify_smooth,
            include_annotations: d.magnify_include_annotations,
        }
    }

    pub fn current_magnify_style(&self) -> MagnifySpec {
        self.selected_annotation()
            .and_then(styles::magnify_spec_of)
            .unwrap_or_else(|| self.tool_magnify_spec(Rect::EMPTY))
    }

    pub fn change_magnify(&mut self, change: impl FnOnce(MagnifySpec) -> MagnifySpec) {
        let mut next = change(self.current_magnify_style());
        next.zoom = next.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if let Some(a) = self
            .selected_annotation()
            .filter(|a| styles::magnify_spec_of(a).is_some())
        {
            let mut after = styles::with_magnify_style(a, next);
            if let screenpaste_core::editor::annotation::AnnotationKind::Magnify {
                view_origin,
                spec,
            } = &mut after.kind
            {
                // A bigger view stays on the capture.
                *view_origin = magnify_geometry::clamp_view_into(*view_origin, spec, self.region);
            }
            self.restyle(after);
        }
        let d = &mut self.defaults;
        d.magnify_shape = next.shape;
        d.magnify_zoom = next.zoom;
        d.magnify_border_width = next.border_thickness;
        d.magnify_border_color = next.border_color;
        d.magnify_connector = next.connector;
        d.magnify_shadow = next.shadow;
        d.magnify_smooth = next.smooth;
        d.magnify_include_annotations = next.include_annotations;
    }

    /// The wheel on a selected magnifier re-zooms it. True whenever one is selected.
    pub fn wheel_selected_magnifier(&mut self, direction: i32) -> bool {
        if self
            .selected_annotation()
            .and_then(styles::magnify_spec_of)
            .is_none()
        {
            return false;
        }
        self.change_magnify(|s| MagnifySpec {
            zoom: s.zoom + f64::from(direction) * MAGNIFY_WHEEL_ZOOM_STEP,
            ..s
        });
        true
    }

    // ---------------------------------------------------------------- colour ---

    /// The colour the options show: the selected annotation's, else the tool's.
    pub fn current_color(&self) -> Color {
        let d = &self.defaults;
        match self.editing_tool() {
            ToolKind::Text => self.current_text_style().color,
            ToolKind::Shape => self.current_shape_style().color,
            ToolKind::Number => self.current_number_spec().fill,
            ToolKind::Line => self.current_line_style().color,
            ToolKind::Magnify => self.current_magnify_style().border_color,
            ToolKind::Highlighter => d.highlighter_color,
            _ => d.pen_color,
        }
    }

    /// A colour for the editing tool, made by `recolor` from the current one. False for the
    /// pens, which keep their opacity apart.
    pub fn recolor(&mut self, recolor: impl FnOnce(Color) -> Color) -> bool {
        match self.editing_tool() {
            ToolKind::Text => self.change_text(|s| TextStyle {
                color: recolor(s.color),
                ..s
            }),
            ToolKind::Shape => self.change_shape(|s| ShapeStyle {
                color: recolor(s.color),
                ..s
            }),
            ToolKind::Number => self.change_number(|s| NumberMarkerSpec {
                fill: recolor(s.fill),
                ..s
            }),
            ToolKind::Line => self.change_line(|s| LineStyle {
                color: recolor(s.color),
                ..s
            }),
            ToolKind::Magnify => self.change_magnify(|s| MagnifySpec {
                border_color: recolor(s.border_color),
                ..s
            }),
            _ => return false,
        }
        true
    }

    /// A swatch (or Alt+C): the colour for the selected annotation or the tool, keeping its
    /// opacity.
    pub fn color_picked(&mut self, c: Color) {
        if self.recolor(|current| c.with_alpha(current.a)) {
            return;
        }
        let rgb = c.with_alpha(255);
        if self.tool == ToolKind::Highlighter {
            self.defaults.highlighter_color = rgb;
        } else {
            self.defaults.pen_color = rgb;
        }
    }

    /// The colour picker: an RGB colour and an opacity.
    pub fn apply_picked_color(&mut self, rgb: Color, opacity: f64) {
        let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.recolor(|_| rgb.with_alpha(a)) {
            return;
        }
        if self.tool == ToolKind::Highlighter {
            self.defaults.highlighter_color = rgb.with_alpha(255);
        } else {
            self.defaults.pen_color = rgb.with_alpha(255);
        }
        self.set_pen_opacity(opacity);
    }

    /// The opacity the colour picker starts with.
    pub fn current_opacity(&self) -> f64 {
        match self.editing_tool() {
            ToolKind::MarkerPen | ToolKind::Highlighter => self.pen_opacity(),
            _ => f64::from(self.current_color().a) / 255.0,
        }
    }

    /// The wheel on a colour swatch: the opacity in 5% steps, of the selected annotation or
    /// the tool. The new opacity, or `None` when the tool has no colour.
    pub fn step_opacity(&mut self, direction: i32) -> Option<f64> {
        if self.recolor(|c| {
            let o = pen_size_step::next_opacity(f64::from(c.a) / 255.0, direction);
            c.with_alpha((o * 255.0).round() as u8)
        }) {
            return Some(f64::from(self.current_color().a) / 255.0);
        }
        if matches!(self.tool, ToolKind::MarkerPen | ToolKind::Highlighter) {
            let o = pen_size_step::next_opacity(self.pen_opacity(), direction);
            self.set_pen_opacity(o);
            return Some(o);
        }
        None
    }

    // ----------------------------------------------------------------- width ---

    /// The editing tool's width-like value (pen width, font size, strength, border, circle,
    /// eraser) with its label's Loc key, or `None` for a tool without one.
    pub fn width_of(&self, tool: ToolKind) -> Option<WidthNote> {
        let d = &self.defaults;
        let (label_key, value) = match tool {
            ToolKind::MarkerPen => ("lbl.width", d.pen_width),
            ToolKind::Highlighter => ("lbl.width", d.highlighter_width),
            ToolKind::Shape => ("lbl.lineWidth", self.current_shape_style().width),
            ToolKind::Line => ("lbl.lineWidth", self.current_line_style().width),
            ToolKind::Text => ("lbl.size", self.current_text_style().size),
            ToolKind::Blur => ("lbl.blurStrength", self.current_blur_spec().strength),
            ToolKind::Magnify => ("lbl.border", self.current_magnify_style().border_thickness),
            ToolKind::Number => ("lbl.size", self.current_number_spec().diameter),
            ToolKind::Eraser => ("lbl.width", d.eraser_width),
            ToolKind::None | ToolKind::Sticker => return None,
        };
        Some(WidthNote { label_key, value })
    }

    /// Set the editing tool's width-like value (a slider, a key, the wheel).
    pub fn set_width(&mut self, tool: ToolKind, value: f64) {
        match tool {
            ToolKind::MarkerPen => self.defaults.pen_width = value,
            ToolKind::Highlighter => self.defaults.highlighter_width = value,
            ToolKind::Shape => self.change_shape(|s| ShapeStyle { width: value, ..s }),
            ToolKind::Line => self.change_line(|s| LineStyle { width: value, ..s }),
            ToolKind::Text => self.change_text(|s| TextStyle { size: value, ..s }),
            ToolKind::Blur => self.change_blur(|s| BlurSpec {
                strength: value,
                ..s
            }),
            ToolKind::Magnify => self.change_magnify(|s| MagnifySpec {
                border_thickness: value,
                ..s
            }),
            ToolKind::Number => self.change_number(|s| NumberMarkerSpec {
                diameter: value,
                ..s
            }),
            ToolKind::Eraser => self.defaults.eraser_width = value,
            ToolKind::None | ToolKind::Sticker => {}
        }
    }

    /// The wheel, 1 / 2 or [ / ]: one step thinner or thicker, the selected annotation or the
    /// tool. What changed, for the size chip.
    pub fn step_width(&mut self, direction: i32) -> Option<WidthNote> {
        let tool = self.editing_tool();
        let current = self.width_of(tool)?;
        let value = pen_size_step::next(tool, current.value, direction);
        self.set_width(tool, value);
        self.width_of(tool)
    }

    /// Tab: the shape's (or the magnifier frame's) kind, an arrow at the line's end, or
    /// Gaussian / mosaic, on the selected annotation too.
    pub fn toggle_variant(&mut self) {
        match self.editing_tool() {
            ToolKind::Shape => self.change_shape(|s| ShapeStyle {
                kind: tool_shortcuts::next_shape_kind(s.kind),
                ..s
            }),
            ToolKind::Line => self.change_line(|s| LineStyle {
                arrow_end: !s.arrow_end,
                ..s
            }),
            ToolKind::Blur => {
                let next = tool_shortcuts::next_blur_kind(self.current_blur_spec().kind);
                self.change_blur_kind(next);
            }
            ToolKind::Magnify => self.change_magnify(|s| MagnifySpec {
                shape: tool_shortcuts::next_shape_kind(s.shape),
                ..s
            }),
            _ => {}
        }
    }
}

fn strength_of(kind: BlurKind, gaussian: f64, mosaic: f64) -> f64 {
    match kind {
        BlurKind::Gaussian => gaussian,
        BlurKind::Mosaic => mosaic,
    }
}
