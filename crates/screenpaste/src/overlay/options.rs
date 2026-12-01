//! What the toolbar shows (C# `BuildToolbar`, `BuildMagnifyOptions`, `BuildNumberOptions`,
//! `BuildEraserOptions`, `RefreshOptions`): the tools row, and the options of the editing tool
//! holding the selected annotation's values or the tool's; and what its controls do.

use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::annotation::{
    Annotation, AnnotationKind, LineStyle, MagnifySpec, ShapeStyle, TextStyle,
};
use screenpaste_core::editor::pen_size_step;
use screenpaste_core::editor::tool_kind::{BlurKind, ShapeKind, ToolKind};
use screenpaste_core::editor::tool_shortcuts;
use screenpaste_core::geom::Rect;
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::ModifierKeys;
use screenpaste_core::rendering::magnify_geometry::{MAX_ZOOM, MIN_ZOOM};
use screenpaste_core::settings::loc;
use screenpaste_core::settings::shortcut_actions::capture_shortcuts as cs;

use super::dialogs::{run_later, with_overlay};
use super::toolbar::Toolbar;
use super::widgets::{Look, SliderId, ToolbarAction, Widget};
use super::{MAX_CUSTOM_COLORS, Overlay, Phase, to_local_px};
use crate::gfx;
use crate::win as platform;
use crate::win::{dialogs as win_dialogs, screen};

/// The standard swatches (C# `Palette`).
const PALETTE: [Color; 7] = [
    Color::from_rgb(0xFF, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xA5, 0x00),
    Color::from_rgb(0xFF, 0xEB, 0x3B),
    Color::from_rgb(0x32, 0xCD, 0x32),
    Color::from_rgb(0x3D, 0xA9, 0xFC),
    Color::from_rgb(0x00, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xFF, 0xFF),
];

/// A sticker never shrinks below this.
const MIN_STICKER: f64 = 16.0;

/// The tools in the toolbar's order, with their glyph and label key.
const TOOLS: [(ToolKind, char, &str); 10] = [
    (ToolKind::MarkerPen, '\u{E70F}', "tool.marker"),
    (ToolKind::Highlighter, '\u{E891}', "tool.highlighter"),
    (ToolKind::Text, '\u{E8D2}', "tool.text"),
    (ToolKind::Shape, '\u{E71A}', "tool.shape"),
    (ToolKind::Line, '\u{E72A}', "tool.line"),
    (ToolKind::Sticker, '\u{E8B9}', "tool.sticker"),
    (ToolKind::Blur, '\u{E80A}', "tool.blur"),
    (ToolKind::Magnify, '\u{E71E}', "tool.magnify"),
    (ToolKind::Number, '\u{2460}', "tool.number"),
    (ToolKind::Eraser, '\u{E75C}', "tool.eraser"),
];

/// "Copy (Ctrl+C)", or the label alone when the action is unbound.
fn with_hotkey(label: String, keys: &str) -> String {
    if keys.trim().is_empty() {
        label
    } else {
        format!("{label} ({})", keys.trim())
    }
}

fn toggle(action: ToolbarAction, text: String, active: bool) -> Widget {
    Widget::Button {
        action,
        look: Look::Text(text),
        active,
        enabled: true,
        tip: String::new(),
    }
}

fn label(key: &str) -> Widget {
    Widget::Label(loc::t(key))
}

fn slider(id: SliderId, min: f64, max: f64, value: f64, readout: String, track: f64) -> Widget {
    Widget::Slider {
        id,
        min,
        max,
        value: value.clamp(min, max),
        readout,
        track,
    }
}

/// The width-like slider of `tool`, in its range, with its readout.
fn width_slider(tool: ToolKind, value: f64, track: f64) -> Option<Widget> {
    let range = pen_size_step::range_of(tool)?;
    Some(slider(
        SliderId::Width,
        range.min,
        range.max,
        value,
        format!("{value:.0}"),
        track,
    ))
}

impl Overlay {
    /// The toolbar's rows for the current state.
    fn toolbar_rows(&self) -> Vec<Vec<Widget>> {
        let options = self.options_row();
        let mut rows = vec![self.tools_row()];
        if !options.is_empty() {
            rows.push(options);
        }
        rows
    }

    fn tools_row(&self) -> Vec<Widget> {
        let map = &self.keys.map;
        let mut row: Vec<Widget> = TOOLS
            .iter()
            .map(|&(tool, glyph, label_key)| {
                let keys = cs::for_tool(tool)
                    .map(|id| map.label(id))
                    .unwrap_or_default();
                let mut tip = with_hotkey(loc::t(label_key), &keys);
                if tool_shortcuts::has_variant(tool) {
                    tip = format!(
                        "{tip} · {}",
                        with_hotkey(loc::t("keys.toolVariant"), &map.label(cs::TOOL_VARIANT))
                    );
                }
                match tool {
                    ToolKind::Magnify => tip = format!("{tip} - {}", loc::t("magnify.hint")),
                    ToolKind::Line => tip = format!("{tip} - {}", loc::t("line.stripHint")),
                    ToolKind::Number => tip = format!("{tip} - {}", loc::t("number.hint")),
                    _ => {}
                }
                let look = if tool == ToolKind::Number {
                    Look::Symbol(glyph, "Segoe UI Symbol")
                } else {
                    Look::Glyph(glyph)
                };
                Widget::Button {
                    action: ToolbarAction::Tool(tool),
                    look,
                    active: self.editor.tool == tool,
                    enabled: true,
                    tip,
                }
            })
            .collect();
        let button = |action, glyph, tip: String, enabled| Widget::Button {
            action,
            look: Look::Glyph(glyph),
            active: false,
            enabled,
            tip,
        };
        let h = &self.editor.history;
        row.push(Widget::Separator);
        row.push(button(
            ToolbarAction::Undo,
            '\u{E7A7}',
            with_hotkey(loc::t("action.undo"), &map.label(cs::UNDO)),
            h.can_undo(),
        ));
        row.push(button(
            ToolbarAction::Redo,
            '\u{E7A6}',
            with_hotkey(loc::t("action.redo"), &map.label(cs::REDO)),
            h.can_redo(),
        ));
        row.push(Widget::Separator);
        row.push(button(
            ToolbarAction::Copy,
            '\u{E8C8}',
            with_hotkey(loc::t("action.copy"), &map.label(cs::COPY)),
            true,
        ));
        row.push(button(
            ToolbarAction::Save,
            '\u{E74E}',
            format!(
                "{} · {}",
                with_hotkey(loc::t("action.save"), &map.label(cs::SAVE)),
                loc::t("action.shiftQuickSave")
            ),
            true,
        ));
        row.push(button(
            ToolbarAction::Pin,
            '\u{E840}',
            with_hotkey(loc::t("action.pin"), &map.label(cs::PIN)),
            true,
        ));
        row.push(button(
            ToolbarAction::Close,
            '\u{E711}',
            with_hotkey(loc::t("action.close"), &map.label(cs::ESCAPE)),
            true,
        ));
        row
    }

    /// The options of the editing tool (none for no tool).
    fn options_row(&self) -> Vec<Widget> {
        let e = &self.editor;
        let tool = e.editing_tool();
        let width = e.width_of(tool).map_or(0.0, |w| w.value);
        let mut row = Vec::new();
        match tool {
            ToolKind::None => return row,
            ToolKind::MarkerPen | ToolKind::Highlighter => {
                row.push(label("lbl.width"));
                row.extend(width_slider(tool, width, 90.0));
                row.push(label("lbl.opacity"));
                let o = e.pen_opacity();
                row.push(slider(
                    SliderId::Opacity,
                    pen_size_step::OPACITY_RANGE.min,
                    1.0,
                    o,
                    format!("{:.0}%", o * 100.0),
                    80.0,
                ));
            }
            ToolKind::Blur => {
                let kind = e.current_blur_spec().kind;
                row.push(label("lbl.type"));
                row.push(toggle(
                    ToolbarAction::BlurKind(BlurKind::Gaussian),
                    loc::t("lbl.gaussian"),
                    kind == BlurKind::Gaussian,
                ));
                row.push(toggle(
                    ToolbarAction::BlurKind(BlurKind::Mosaic),
                    loc::t("lbl.mosaic"),
                    kind == BlurKind::Mosaic,
                ));
                row.push(label("lbl.blurStrength"));
                row.extend(width_slider(tool, width, 130.0));
                return row;
            }
            ToolKind::Text => {
                let t = e.current_text_style();
                row.push(label("lbl.font"));
                row.push(Widget::Font(t.font.clone()));
                row.push(label("lbl.size"));
                row.extend(width_slider(tool, width, 90.0));
                row.push(label("lbl.style"));
                let style = |action, look, active| Widget::Button {
                    action,
                    look,
                    active,
                    enabled: true,
                    tip: String::new(),
                };
                row.push(style(ToolbarAction::Bold, Look::Bold, t.bold));
                row.push(style(ToolbarAction::Italic, Look::Italic, t.italic));
                row.push(style(
                    ToolbarAction::Strikethrough,
                    Look::Strike,
                    t.strikethrough,
                ));
            }
            ToolKind::Shape => {
                let s = e.current_shape_style();
                row.push(label("lbl.shape"));
                row.extend(shape_kinds(s.kind, ToolbarAction::ShapeKind));
                row.push(label("lbl.style"));
                row.push(toggle(
                    ToolbarAction::ShapeFilled(false),
                    loc::t("style.outline"),
                    !s.filled,
                ));
                row.push(toggle(
                    ToolbarAction::ShapeFilled(true),
                    loc::t("style.fill"),
                    s.filled,
                ));
                row.push(label("lbl.lineWidth"));
                row.extend(width_slider(tool, width, 90.0));
            }
            ToolKind::Line => {
                let s = e.current_line_style();
                row.push(label("lbl.lineWidth"));
                row.extend(width_slider(tool, width, 90.0));
                row.push(toggle(
                    ToolbarAction::ArrowStart,
                    loc::t("line.arrowStart"),
                    s.arrow_start,
                ));
                row.push(toggle(
                    ToolbarAction::ArrowEnd,
                    loc::t("line.arrowEnd"),
                    s.arrow_end,
                ));
            }
            ToolKind::Sticker => {
                row.push(toggle(
                    ToolbarAction::ChooseSticker,
                    loc::t("sticker.choose"),
                    false,
                ));
                row.push(Widget::Label(loc::t("sticker.hint")));
                return row;
            }
            ToolKind::Magnify => {
                let m = e.current_magnify_style();
                row.push(label("lbl.shape"));
                row.extend(shape_kinds(m.shape, ToolbarAction::MagnifyShape));
                row.push(label("lbl.zoom"));
                row.push(slider(
                    SliderId::Zoom,
                    MIN_ZOOM,
                    MAX_ZOOM,
                    m.zoom,
                    format!("{:.1}×", m.zoom),
                    90.0,
                ));
                row.push(label("lbl.border"));
                row.extend(width_slider(tool, width, 70.0));
                row.push(toggle(
                    ToolbarAction::MagnifyConnector,
                    loc::t("magnify.connector"),
                    m.connector,
                ));
                row.push(toggle(
                    ToolbarAction::MagnifyShadow,
                    loc::t("magnify.shadow"),
                    m.shadow,
                ));
                row.push(toggle(
                    ToolbarAction::MagnifySmooth,
                    loc::t("magnify.smooth"),
                    m.smooth,
                ));
                row.push(toggle(
                    ToolbarAction::MagnifyAnnotations,
                    loc::t("magnify.withAnnotations"),
                    m.include_annotations,
                ));
            }
            ToolKind::Number => {
                row.push(label("lbl.size"));
                row.extend(width_slider(tool, width, 90.0));
                row.push(label("number.next"));
                row.push(toggle(
                    ToolbarAction::NumberStep(-1),
                    "\u{2212}".to_owned(),
                    false,
                ));
                row.push(Widget::Label(e.doc.numbers.next().to_string()));
                row.push(toggle(ToolbarAction::NumberStep(1), "+".to_owned(), false));
            }
            ToolKind::Eraser => {
                row.push(label("lbl.width"));
                row.extend(width_slider(tool, width, 90.0));
                row.push(Widget::Label(loc::t("eraser.hint")));
                return row;
            }
        }
        row.push(label("lbl.color"));
        self.push_swatches(&mut row);
        row
    }

    /// The palette, the custom colours and the "+" for the colour picker; the swatch of the
    /// colour the options show is marked.
    fn push_swatches(&self, row: &mut Vec<Widget>) {
        let current = self.editor.current_color();
        let same = |c: &Color| c.r == current.r && c.g == current.g && c.b == current.b;
        row.extend(PALETTE.iter().map(|c| Widget::Swatch {
            color: *c,
            custom: false,
            selected: same(c),
        }));
        row.extend(self.custom_colors.iter().map(|c| Widget::Swatch {
            color: *c,
            custom: true,
            selected: same(c),
        }));
        row.push(Widget::Button {
            action: ToolbarAction::MoreColors,
            look: Look::Text("\u{FF0B}".to_owned()),
            active: false,
            enabled: true,
            tip: loc::t("color.more"),
        });
    }

    /// Lay the toolbar out again for the current state (editing only).
    pub(super) fn relayout_toolbar(&mut self) {
        if self.phase != Phase::Editing || self.toolbar_hidden {
            self.toolbar = None;
            return;
        }
        let rows = self.toolbar_rows();
        let c = self.selection.center();
        let m = screen::monitor_at(c.x as i32 + self.screen.x, c.y as i32 + self.screen.y);
        let monitor = to_local_px(&m.bounds, &self.screen).to_rect();
        let toolbar = self.toolbar.get_or_insert_with(Toolbar::new);
        toolbar.layout(&rows, self.selection, monitor, m.scale);
    }

    /// Put the toolbar back in its place by the region (the region moved or changed).
    pub(super) fn place_toolbar(&mut self) {
        if let Some(t) = &mut self.toolbar {
            t.reset_place();
        }
        self.relayout_toolbar();
    }

    /// A right-click on the toolbar: a custom swatch removes its colour.
    pub(super) fn toolbar_right_click(&mut self, p: screenpaste_core::geom::Point) {
        let action = self.toolbar.as_ref().and_then(|t| t.right_click(p));
        if let Some(action) = action {
            self.on_toolbar(action);
        }
    }

    /// Do what a toolbar control says.
    pub(super) fn on_toolbar(&mut self, action: ToolbarAction) {
        let e = &mut self.editor;
        match action {
            ToolbarAction::Tool(tool) => {
                self.switch_tool(tool);
                return self.refresh();
            }
            ToolbarAction::Undo => e.undo(),
            ToolbarAction::Redo => e.redo(),
            ToolbarAction::Copy => {
                return self.run_output_action(
                    screenpaste_core::editor::output_action::OutputAction::Copy,
                );
            }
            ToolbarAction::Save => {
                let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
                return self.save_clicked(shift);
            }
            ToolbarAction::Pin => {
                return self
                    .run_output_action(screenpaste_core::editor::output_action::OutputAction::Pin);
            }
            ToolbarAction::Close => return self.close(),
            ToolbarAction::Color(c) => e.color_picked(c),
            ToolbarAction::MoreColors => self.open_color_picker(),
            ToolbarAction::RemoveCustomColor(c) => self.custom_colors.retain(|x| *x != c),
            ToolbarAction::OpacityStep(direction) => {
                if let Some(o) = e.step_opacity(direction) {
                    let note = format!("{} {:.0}%", loc::t("lbl.opacity"), o * 100.0);
                    self.flash_size_note(note);
                }
            }
            ToolbarAction::Slider(id, value) => self.slide(id, value),
            ToolbarAction::ShapeKind(kind) => e.change_shape(|s| ShapeStyle { kind, ..s }),
            ToolbarAction::ShapeFilled(filled) => e.change_shape(|s| ShapeStyle { filled, ..s }),
            ToolbarAction::ArrowStart => e.change_line(|s| LineStyle {
                arrow_start: !s.arrow_start,
                ..s
            }),
            ToolbarAction::ArrowEnd => e.change_line(|s| LineStyle {
                arrow_end: !s.arrow_end,
                ..s
            }),
            ToolbarAction::BlurKind(kind) => e.change_blur_kind(kind),
            ToolbarAction::Bold => e.change_text(|s| TextStyle { bold: !s.bold, ..s }),
            ToolbarAction::Italic => e.change_text(|s| TextStyle {
                italic: !s.italic,
                ..s
            }),
            ToolbarAction::Strikethrough => e.change_text(|s| TextStyle {
                strikethrough: !s.strikethrough,
                ..s
            }),
            ToolbarAction::Font(font) => e.change_text(|s| TextStyle { font, ..s }),
            ToolbarAction::MagnifyShape(shape) => e.change_magnify(|s| MagnifySpec { shape, ..s }),
            ToolbarAction::MagnifyConnector => e.change_magnify(|s| MagnifySpec {
                connector: !s.connector,
                ..s
            }),
            ToolbarAction::MagnifyShadow => e.change_magnify(|s| MagnifySpec {
                shadow: !s.shadow,
                ..s
            }),
            ToolbarAction::MagnifySmooth => e.change_magnify(|s| MagnifySpec {
                smooth: !s.smooth,
                ..s
            }),
            ToolbarAction::MagnifyAnnotations => e.change_magnify(|s| MagnifySpec {
                include_annotations: !s.include_annotations,
                ..s
            }),
            ToolbarAction::NumberStep(delta) => {
                e.step_next_number(delta);
            }
            ToolbarAction::ChooseSticker => self.add_sticker(),
        }
        self.refresh();
    }

    /// A slider moved: the editing tool's width, the pen's opacity or the magnifier's zoom.
    fn slide(&mut self, id: SliderId, value: f64) {
        let e = &mut self.editor;
        match id {
            SliderId::Width => {
                // The slider's range is the tool's; its readout shows whole values.
                let tool = e.editing_tool();
                e.set_width(tool, value.round());
            }
            SliderId::Opacity => e.set_pen_opacity((value * 100.0).round() / 100.0),
            SliderId::Zoom => e.change_magnify(|s| MagnifySpec {
                zoom: (value * 10.0).round() / 10.0,
                ..s
            }),
        }
    }

    // ---------------------------------------------------------------- colours ---

    /// The "+": the colour picker. The colour becomes the tool's (or the selected
    /// annotation's), keeping the current opacity, and a reusable swatch, remembered across
    /// captures.
    fn open_color_picker(&mut self) {
        let request = crate::ui::color_picker::Request {
            rgb: self.editor.current_color().with_alpha(255),
            opacity: self.editor.current_opacity(),
            anchor: None,
            owner: Some(self.hwnd),
            // The overlay keeps its own swatches and saves them when the capture ends.
            remember: false,
        };
        // From the command handling: opening the picker disables the overlay, which must
        // hear that (lost capture, deactivation) with no borrow held.
        run_later(move || {
            crate::ui::color_picker::open(
                request,
                Box::new(|picked| {
                    let Some(picked) = picked else { return };
                    with_overlay(|o| {
                        o.editor.apply_picked_color(picked.rgb, picked.opacity);
                        o.add_custom_color(picked.rgb);
                    });
                }),
            );
        });
    }

    /// Remember a picked colour as a swatch (the oldest goes past the limit).
    fn add_custom_color(&mut self, c: Color) {
        let c = c.with_alpha(255);
        if PALETTE.contains(&c) || self.custom_colors.contains(&c) {
            return;
        }
        self.custom_colors.push(c);
        if self.custom_colors.len() > MAX_CUSTOM_COLORS {
            self.custom_colors.remove(0);
        }
    }

    // --------------------------------------------------------------- stickers ---

    /// The sticker tool's "choose image": an image file, placed in the region.
    pub(super) fn add_sticker(&mut self) {
        let owner = self.hwnd;
        run_later(move || {
            let Some(path) = win_dialogs::open_image_path(
                owner,
                &loc::t("img.chooseTitle"),
                &loc::t("img.filter"),
            ) else {
                return;
            };
            match gfx::load_image_file(&path) {
                Ok(img) => {
                    with_overlay(|o| o.place_sticker(img));
                }
                Err(_) => platform::message_box(Some(owner), &loc::t("img.loadFail"), true),
            }
        });
    }

    /// Ctrl+V with an image on the clipboard (and nothing typed): paste it as a sticker.
    pub(super) fn paste_sticker(&mut self) -> bool {
        if self.phase != Phase::Editing || self.editor.text.is_some() {
            return false;
        }
        match crate::win::clipboard::read(Some(self.hwnd)) {
            Some(crate::win::clipboard::ClipContent::Image(img)) => {
                self.place_sticker(img);
                true
            }
            _ => false,
        }
    }

    /// `img` as a sticker, fitted within 90% of the region keeping its aspect, centred,
    /// selected; one undo step.
    fn place_sticker(&mut self, img: BgraImage) {
        let r = self.selection;
        let (iw, ih) = (
            f64::from(img.width().max(1)),
            f64::from(img.height().max(1)),
        );
        let scale = (r.width * 0.9 / iw).min(r.height * 0.9 / ih).min(1.0);
        let (w, h) = ((iw * scale).max(MIN_STICKER), (ih * scale).max(MIN_STICKER));
        let frame = Rect::new(r.x + (r.width - w) / 2.0, r.y + (r.height - h) / 2.0, w, h);
        let id = self.editor.add(Annotation::new(AnnotationKind::Sticker {
            frame,
            image: Arc::new(img),
        }));
        self.editor.select_tool(ToolKind::Sticker);
        self.editor.select(id);
        self.refresh();
    }
}

/// Rectangle / rounded / ellipse toggles.
fn shape_kinds(current: ShapeKind, action: fn(ShapeKind) -> ToolbarAction) -> Vec<Widget> {
    [
        (ShapeKind::Rectangle, "shape.rect"),
        (ShapeKind::RoundedRectangle, "shape.rounded"),
        (ShapeKind::Ellipse, "shape.ellipse"),
    ]
    .into_iter()
    .map(|(kind, key)| toggle(action(kind), loc::t(key), current == kind))
    .collect()
}
