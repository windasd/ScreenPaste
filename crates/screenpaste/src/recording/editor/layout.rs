//! The editor window's layout (C# `RecordingEditorWindow` constructor and
//! `BuildOptionPanels`): the preview on top, then the transport and tools row, the current
//! tool's options row, the timeline, the hint line, and the format with the Save / Quick save
//! / Cancel buttons (or the export progress) at the bottom.
//!
//! The window is not resizable, so its size is worked out once from the clip and the widest
//! row; the rows themselves are rebuilt as a flat list of [`Widget`]s whenever the state
//! changes, and that list is what is painted and hit-tested. Sizes are DIPs times the
//! monitor's scale: one Direct2D unit is one physical pixel here.

use screenpaste_core::color::Color;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::ShapeKind;
use screenpaste_core::geom::{Point, Rect, Size};
use screenpaste_core::recording::editor::{MAX_CUSTOM_COLORS, fit_centered, same_rgb};
use screenpaste_core::recording::format::RecordingFormat;
use screenpaste_core::settings::loc;

use super::annotate::Tool;
use crate::gfx::paint::{Font, measure_text};

const MARGIN: f64 = 14.0;
const TRANSPORT_TOP: f64 = 10.0;
const TRANSPORT_H: f64 = 28.0;
const PLAY_W: f64 = 34.0;
const ICON_W: f64 = 30.0;
const ICON_H: f64 = 26.0;
const BUTTON_MARGIN: f64 = 2.0;
const TIME_GAP: f64 = 10.0;
const TOOLS_GAP: f64 = 16.0;
const UNDO_GAP: f64 = 10.0;
const OPTIONS_TOP: f64 = 6.0;
const OPTIONS_H: f64 = 26.0;
const TIMELINE_TOP: f64 = 8.0;
const TIMELINE_H: f64 = 36.0;
const HINT_TOP: f64 = 4.0;
const HINT_H: f64 = 16.0;
const BOTTOM_TOP: f64 = 12.0;
const BOTTOM_H: f64 = 30.0;
const LABEL_LEFT: f64 = 8.0;
const LABEL_RIGHT: f64 = 4.0;
const TEXT_PAD: f64 = 8.0;
const SMALL_H: f64 = 22.0;
const STYLE_SIZE: f64 = 24.0;
const SWATCH: f64 = 16.0;
const PLUS_W: f64 = 18.0;
const SLIDER_W: f64 = 90.0;
const BLUR_SLIDER_W: f64 = 130.0;
const READOUT_W: f64 = 28.0;
const FONT_COMBO_W: f64 = 150.0;
const FORMAT_W: f64 = 52.0;
const ACTION_MIN_W: f64 = 84.0;
const ACTION_PAD: f64 = 10.0;
const ACTION_GAP: f64 = 8.0;
const ACTION_H: f64 = 28.0;
const PROGRESS_H: f64 = 8.0;
const PROGRESS_TEXT_W: f64 = 120.0;

/// Text sizes, in DIPs.
pub(super) const UI_FONT: f64 = 12.0;
pub(super) const TIME_FONT: f64 = 13.0;
pub(super) const HINT_FONT: f64 = 11.0;
pub(super) const GLYPH_FONT: f64 = 14.0;
pub(super) const GLYPH_FAMILY: &str = "Segoe MDL2 Assets";

// Segoe MDL2 Assets glyphs (C# `Glyph*`).
const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_PAUSE: char = '\u{E769}';
const GLYPH_TEXT: char = '\u{E8D2}';
const GLYPH_SHAPE: char = '\u{E71A}';
const GLYPH_LINE: char = '\u{E72A}';
const GLYPH_STICKER: char = '\u{E8B9}';
const GLYPH_UNDO: char = '\u{E7A7}';
const GLYPH_REDO: char = '\u{E7A6}';

/// The colour swatches (C# `Palette`: Red, Orange, #FFEB3B, LimeGreen, #3DA9FC, Black,
/// White).
pub(super) const PALETTE: [Color; 7] = [
    Color::from_rgb(0xFF, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xA5, 0x00),
    Color::from_rgb(0xFF, 0xEB, 0x3B),
    Color::from_rgb(0x32, 0xCD, 0x32),
    Color::from_rgb(0x3D, 0xA9, 0xFC),
    Color::from_rgb(0x00, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xFF, 0xFF),
];

/// The vertical space the controls take besides the preview, and the horizontal margins,
/// in DIPs (for fitting the preview to the screen).
pub(super) const CHROME_DIP: Size = Size::new(
    2.0 * MARGIN,
    2.0 * MARGIN
        + TRANSPORT_TOP
        + TRANSPORT_H
        + OPTIONS_TOP
        + OPTIONS_H
        + TIMELINE_TOP
        + TIMELINE_H
        + HINT_TOP
        + HINT_H
        + BOTTOM_TOP
        + BOTTOM_H,
);

/// A slider of the options row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SliderId {
    TextSize,
    ShapeWidth,
    LineWidth,
    BlurStrength,
}

impl SliderId {
    /// The slider's range (C# `Slider.Minimum` / `Maximum`).
    pub fn range(self) -> (f64, f64) {
        match self {
            SliderId::TextSize => (10.0, 96.0),
            SliderId::ShapeWidth | SliderId::LineWidth => (1.0, 20.0),
            SliderId::BlurStrength => (2.0, 40.0),
        }
    }
}

/// What clicking a widget does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Action {
    PlayPause,
    Tool(Tool),
    Undo,
    Redo,
    Bold,
    Italic,
    Strike,
    ShapeKind(ShapeKind),
    ShapeFilled(bool),
    ArrowStart,
    ArrowEnd,
    Color(Color),
    MoreColors,
    ChooseSticker,
    Slider(SliderId),
    Format(RecordingFormat),
    Save,
    QuickSave,
    Cancel,
    CancelExport,
}

/// How a widget is drawn.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Look {
    /// A Segoe MDL2 Assets icon button.
    Glyph(char),
    /// A button with a text label.
    Text(String),
    /// A text-style toggle: 'B' bold, 'I' italic, 'S' struck through.
    Style(char),
    Label(String),
    /// A slider's value, right-aligned.
    Readout(String),
    /// The transport's time readout.
    Time(String),
    Swatch(Color),
    /// The "more colours" button.
    Plus,
    Slider {
        value: f64,
        min: f64,
        max: f64,
    },
    /// Where the font family combo box (a child window) goes.
    FontCombo,
    Progress(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Widget {
    pub rect: Rect,
    pub look: Look,
    pub action: Option<Action>,
    /// A chosen tool, toggle or swatch.
    pub active: bool,
    pub enabled: bool,
    /// The default button (Enter).
    pub emphasis: bool,
    /// A custom swatch (a right-click removes it).
    pub removable: bool,
    /// Shown on the hint line while hovered (C# tooltips).
    pub tip: Option<String>,
}

/// What the rows show right now.
pub(super) struct State<'a> {
    pub playing: bool,
    pub readout: String,
    pub tool: Tool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub defaults: &'a ToolDefaults,
    pub custom: &'a [Color],
    pub format: RecordingFormat,
    /// Export progress in `[0, 1]` while exporting.
    pub exporting: Option<f64>,
    pub undo_hotkey: &'a str,
    pub redo_hotkey: &'a str,
}

/// The fixed geometry of the window, in client px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Geometry {
    pub scale: f64,
    pub client: Size,
    /// The preview box (its 1 px border included).
    pub preview: Rect,
    /// Where the frame shows inside the preview box.
    pub video: Rect,
    pub transport: Rect,
    pub options: Rect,
    pub timeline: Rect,
    pub hint: Rect,
    pub bottom: Rect,
}

impl Geometry {
    /// Lay out a window for a `video`-px clip with a `preview_box` (px) at `scale`.
    pub fn new(scale: f64, preview_box: Size, video: Size) -> Geometry {
        let s = scale;
        let content_w = preview_box.width.max(widest_row(s));
        let client_w = (content_w + 2.0 * MARGIN * s).ceil();
        let left = MARGIN * s;
        let row = |top: f64, gap: f64, h: f64| Rect::new(left, top + gap * s, content_w, h * s);
        let preview = Rect::new(
            ((client_w - preview_box.width) / 2.0).round(),
            MARGIN * s,
            preview_box.width.round(),
            preview_box.height.round(),
        );
        let transport = row(preview.bottom(), TRANSPORT_TOP, TRANSPORT_H);
        let options = row(transport.bottom(), OPTIONS_TOP, OPTIONS_H);
        let timeline = row(options.bottom(), TIMELINE_TOP, TIMELINE_H);
        let hint = row(timeline.bottom(), HINT_TOP, HINT_H);
        let bottom = row(hint.bottom(), BOTTOM_TOP, BOTTOM_H);
        let client = Size::new(client_w, (bottom.bottom() + MARGIN * s).ceil());
        let video_rect = fit_centered(video, preview.inflate(-1.0, -1.0));
        Geometry {
            scale,
            client,
            preview,
            video: Rect::new(
                video_rect.x.round(),
                video_rect.y.round(),
                video_rect.width.round().max(2.0),
                video_rect.height.round().max(2.0),
            ),
            transport,
            options,
            timeline,
            hint,
            bottom,
        }
    }

    /// Build every widget for `st`.
    pub fn widgets(&self, st: &State<'_>) -> Vec<Widget> {
        let mut out = Vec::new();
        transport_row(&mut Row::new(self.transport, self.scale, &mut out), st);
        options_row(&mut Row::new(self.options, self.scale, &mut out), st);
        bottom_row(self.bottom, self.scale, &mut out, st);
        out
    }
}

/// The widest any row can get (every option row with all custom swatches), in px.
fn widest_row(s: f64) -> f64 {
    let defaults = ToolDefaults::from_settings(
        &screenpaste_core::settings::app_settings::AppSettings::default(),
    );
    let custom = [Color::BLACK; MAX_CUSTOM_COLORS];
    let tools = [
        Tool::None,
        Tool::Text,
        Tool::Shape,
        Tool::Line,
        Tool::Blur,
        Tool::Sticker,
    ];
    let probe = Rect::new(0.0, 0.0, f64::MAX / 4.0, 30.0);
    let mut widest: f64 = 0.0;
    for tool in tools {
        let st = State {
            playing: false,
            readout: "00:00.0 / 00:00.0".to_owned(),
            tool,
            can_undo: true,
            can_redo: true,
            defaults: &defaults,
            custom: &custom,
            format: RecordingFormat::Gif,
            exporting: None,
            undo_hotkey: "",
            redo_hotkey: "",
        };
        let mut out = Vec::new();
        transport_row(&mut Row::new(probe, s, &mut out), &st);
        options_row(&mut Row::new(probe, s, &mut out), &st);
        widest = out.iter().map(|w| w.rect.right()).fold(widest, f64::max);
    }
    // The bottom row: the format choice and the three buttons.
    let mut bottom_w =
        measure(&loc::t("set.recordFormat"), UI_FONT * s).width + 6.0 * s + 3.0 * FORMAT_W * s;
    for key in ["common.save", "set.quickSave", "common.cancel"] {
        bottom_w += ACTION_GAP * s + action_width(&loc::t(key), s);
    }
    widest.max(bottom_w + 24.0 * s)
}

pub(super) fn ui_font(s: f64) -> Font<'static> {
    Font::ui(UI_FONT * s)
}

fn measure(text: &str, size: f64) -> Size {
    measure_text(text, &Font::ui(size))
}

fn action_width(label: &str, s: f64) -> f64 {
    (measure(label, UI_FONT * s).width + 2.0 * ACTION_PAD * s).max(ACTION_MIN_W * s)
}

/// Places widgets left to right, centred vertically in a row.
struct Row<'a> {
    x: f64,
    bounds: Rect,
    s: f64,
    out: &'a mut Vec<Widget>,
}

impl<'a> Row<'a> {
    fn new(bounds: Rect, s: f64, out: &'a mut Vec<Widget>) -> Row<'a> {
        Row {
            x: bounds.x,
            bounds,
            s,
            out,
        }
    }

    fn skip(&mut self, dip: f64) {
        self.x += dip * self.s;
    }

    /// A widget `w` × `h` px at the cursor.
    fn place(&mut self, w: f64, h: f64, look: Look, action: Option<Action>) -> &mut Widget {
        let rect = Rect::new(
            self.x.round(),
            (self.bounds.y + (self.bounds.height - h) / 2.0).round(),
            w.round(),
            h.round(),
        );
        self.x += w;
        self.out.push(Widget {
            rect,
            look,
            action,
            active: false,
            enabled: true,
            emphasis: false,
            removable: false,
            tip: None,
        });
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    fn label(&mut self, text: String) {
        self.skip(LABEL_LEFT);
        let size = measure(&text, UI_FONT * self.s);
        self.place(size.width, size.height, Look::Label(text), None);
        self.skip(LABEL_RIGHT);
    }

    fn text_button(&mut self, text: String, action: Action, active: bool) -> &mut Widget {
        self.skip(BUTTON_MARGIN);
        let w = measure(&text, UI_FONT * self.s).width + 2.0 * TEXT_PAD * self.s;
        let h = SMALL_H * self.s;
        let widget = self.place(w, h, Look::Text(text), Some(action));
        widget.active = active;
        self.x += BUTTON_MARGIN * self.s;
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    fn glyph(&mut self, glyph: char, action: Action, w: f64, h: f64) -> &mut Widget {
        self.skip(BUTTON_MARGIN);
        let s = self.s;
        self.place(w * s, h * s, Look::Glyph(glyph), Some(action));
        self.skip(BUTTON_MARGIN);
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    fn slider(&mut self, id: SliderId, value: f64, width_dip: f64) {
        let (min, max) = id.range();
        let s = self.s;
        self.place(
            width_dip * s,
            SMALL_H * s,
            Look::Slider { value, min, max },
            Some(Action::Slider(id)),
        );
        self.place(
            READOUT_W * s,
            SMALL_H * s,
            Look::Readout(format!("{value:.0}")),
            None,
        );
    }

    fn swatches(&mut self, current: Color, custom: &[Color]) {
        let s = self.s;
        let all = PALETTE
            .iter()
            .map(|c| (*c, false))
            .chain(custom.iter().map(|c| (*c, true)));
        for (color, removable) in all {
            self.skip(BUTTON_MARGIN);
            let w = self.place(
                SWATCH * s,
                SWATCH * s,
                Look::Swatch(color),
                Some(Action::Color(color)),
            );
            w.active = same_rgb(color, current);
            w.removable = removable;
            if removable {
                w.tip = Some(loc::t("color.removeHint"));
            }
            self.skip(BUTTON_MARGIN);
        }
        self.skip(4.0 - BUTTON_MARGIN);
        let plus = self.place(PLUS_W * s, SWATCH * s, Look::Plus, Some(Action::MoreColors));
        plus.tip = Some(loc::t("color.more"));
        self.skip(BUTTON_MARGIN);
    }
}

/// The play button's glyph: pause while playing.
pub(super) fn play_glyph(playing: bool) -> char {
    if playing { GLYPH_PAUSE } else { GLYPH_PLAY }
}

fn transport_row(row: &mut Row<'_>, st: &State<'_>) {
    let s = row.s;
    let editable = st.exporting.is_none();
    let glyph = play_glyph(st.playing);
    let play = row.place(
        PLAY_W * s,
        TRANSPORT_H * s,
        Look::Glyph(glyph),
        Some(Action::PlayPause),
    );
    play.enabled = editable;
    row.skip(TIME_GAP);
    let time_w = measure("00:00.0 / 00:00.0", TIME_FONT * s).width + 4.0 * s;
    row.place(
        time_w,
        TRANSPORT_H * s,
        Look::Time(st.readout.clone()),
        None,
    );
    row.skip(TOOLS_GAP);
    let icons = [
        (GLYPH_TEXT, "tool.text", Tool::Text),
        (GLYPH_SHAPE, "tool.shape", Tool::Shape),
        (GLYPH_LINE, "tool.line", Tool::Line),
        (GLYPH_STICKER, "tool.sticker", Tool::Sticker),
    ];
    for (glyph, tip, tool) in icons {
        let w = row.glyph(glyph, Action::Tool(tool), ICON_W, ICON_H);
        w.active = st.tool == tool;
        w.enabled = editable;
        w.tip = Some(loc::t(tip));
    }
    for (key, tool) in [("lbl.gaussian", Tool::Blur), ("lbl.mosaic", Tool::Mosaic)] {
        let w = row.text_button(loc::t(key), Action::Tool(tool), st.tool == tool);
        w.enabled = editable;
    }
    row.skip(UNDO_GAP - BUTTON_MARGIN);
    let tip = |key: &str, hotkey: &str| match hotkey.trim() {
        "" => loc::t(key),
        hotkey => format!("{} ({hotkey})", loc::t(key)),
    };
    let undo = row.glyph(GLYPH_UNDO, Action::Undo, ICON_W, ICON_H);
    undo.enabled = editable && st.can_undo;
    undo.tip = Some(tip("action.undo", st.undo_hotkey));
    let redo = row.glyph(GLYPH_REDO, Action::Redo, ICON_W, ICON_H);
    redo.enabled = editable && st.can_redo;
    redo.tip = Some(tip("action.redo", st.redo_hotkey));
}

fn options_row(row: &mut Row<'_>, st: &State<'_>) {
    let d = st.defaults;
    let s = row.s;
    match st.tool {
        Tool::Text => {
            row.label(loc::t("lbl.font"));
            row.place(FONT_COMBO_W * s, SMALL_H * s, Look::FontCombo, None);
            row.label(loc::t("lbl.size"));
            row.slider(SliderId::TextSize, d.text_size, SLIDER_W);
            row.label(loc::t("lbl.style"));
            for (c, action, on) in [
                ('B', Action::Bold, d.text_bold),
                ('I', Action::Italic, d.text_italic),
                ('S', Action::Strike, d.text_strikethrough),
            ] {
                row.skip(BUTTON_MARGIN);
                row.place(STYLE_SIZE * s, STYLE_SIZE * s, Look::Style(c), Some(action))
                    .active = on;
                row.skip(BUTTON_MARGIN);
            }
            row.label(loc::t("lbl.color"));
            row.swatches(d.text_color, st.custom);
        }
        Tool::Shape => {
            row.label(loc::t("lbl.shape"));
            for (key, kind) in [
                ("shape.rect", ShapeKind::Rectangle),
                ("shape.rounded", ShapeKind::RoundedRectangle),
                ("shape.ellipse", ShapeKind::Ellipse),
            ] {
                row.text_button(loc::t(key), Action::ShapeKind(kind), d.shape_kind == kind);
            }
            row.label(loc::t("lbl.style"));
            for (key, filled) in [("style.outline", false), ("style.fill", true)] {
                row.text_button(
                    loc::t(key),
                    Action::ShapeFilled(filled),
                    d.shape_filled == filled,
                );
            }
            row.label(loc::t("lbl.lineWidth"));
            row.slider(SliderId::ShapeWidth, d.shape_width, SLIDER_W);
            row.label(loc::t("lbl.color"));
            row.swatches(d.shape_color, st.custom);
        }
        Tool::Line => {
            row.label(loc::t("lbl.lineWidth"));
            row.slider(SliderId::LineWidth, d.line_width, SLIDER_W);
            row.text_button(
                loc::t("line.arrowStart"),
                Action::ArrowStart,
                d.line_arrow_start,
            );
            row.text_button(loc::t("line.arrowEnd"), Action::ArrowEnd, d.line_arrow_end);
            row.label(loc::t("lbl.color"));
            row.swatches(d.line_color, st.custom);
        }
        Tool::Blur | Tool::Mosaic => {
            row.label(loc::t("lbl.blurStrength"));
            let value = if st.tool == Tool::Mosaic {
                d.mosaic_strength
            } else {
                d.gaussian_strength
            };
            row.slider(SliderId::BlurStrength, value, BLUR_SLIDER_W);
        }
        Tool::Sticker => {
            row.text_button(loc::t("sticker.choose"), Action::ChooseSticker, false);
            row.label(loc::t("sticker.hint"));
        }
        Tool::None => {}
    }
}

fn bottom_row(bounds: Rect, s: f64, out: &mut Vec<Widget>, st: &State<'_>) {
    let editable = st.exporting.is_none();
    let mut row = Row::new(bounds, s, out);
    let label = loc::t("set.recordFormat");
    let size = measure(&label, UI_FONT * s);
    row.place(size.width, size.height, Look::Label(label), None);
    row.skip(6.0);
    for format in [
        RecordingFormat::Gif,
        RecordingFormat::Mp4,
        RecordingFormat::WebP,
    ] {
        let name = match format {
            RecordingFormat::Gif => "GIF",
            RecordingFormat::Mp4 => "MP4",
            RecordingFormat::WebP => "WebP",
        };
        let w = row.place(
            FORMAT_W * s,
            ACTION_H * s,
            Look::Text(name.to_owned()),
            Some(Action::Format(format)),
        );
        w.active = st.format == format;
        w.enabled = editable;
    }
    let left = row.x + 16.0 * s;

    // Right-aligned: the action buttons, or the progress row while exporting.
    let mut flow = RightFlow {
        right: bounds.right(),
        bounds,
        gap: ACTION_GAP * s,
        out,
    };
    match st.exporting {
        Some(progress) => {
            let cancel = loc::t("common.cancel");
            let w = action_width(&cancel, s);
            flow.place(
                w,
                ACTION_H * s,
                Look::Text(cancel),
                Some(Action::CancelExport),
            );
            let percent = (progress.clamp(0.0, 1.0) * 100.0) as i32;
            let text = loc::tf("edit.exporting", &[&percent]);
            let height = measure(&text, UI_FONT * s).height;
            flow.place(PROGRESS_TEXT_W * s, height, Look::Label(text), None);
            let bar_w = (flow.right - left).max(10.0 * s);
            flow.place(bar_w, PROGRESS_H * s, Look::Progress(progress), None);
        }
        None => {
            for (key, action, emphasis) in [
                ("common.cancel", Action::Cancel, false),
                ("set.quickSave", Action::QuickSave, false),
                ("common.save", Action::Save, true),
            ] {
                let text = loc::t(key);
                let w = action_width(&text, s);
                flow.place(w, ACTION_H * s, Look::Text(text), Some(action))
                    .emphasis = emphasis;
            }
        }
    }
}

/// Places widgets right to left from the end of a row, centred vertically.
struct RightFlow<'a> {
    right: f64,
    bounds: Rect,
    gap: f64,
    out: &'a mut Vec<Widget>,
}

impl RightFlow<'_> {
    fn place(&mut self, w: f64, h: f64, look: Look, action: Option<Action>) -> &mut Widget {
        let rect = Rect::new(
            (self.right - w).round(),
            (self.bounds.y + (self.bounds.height - h) / 2.0).round(),
            w.round(),
            h.round(),
        );
        self.right -= w + self.gap;
        self.out.push(Widget {
            rect,
            look,
            action,
            active: false,
            enabled: true,
            emphasis: false,
            removable: false,
            tip: None,
        });
        let last = self.out.len() - 1;
        &mut self.out[last]
    }
}

/// The index of the enabled, clickable widget under `p`.
pub(super) fn hit(widgets: &[Widget], p: Point) -> Option<usize> {
    widgets
        .iter()
        .position(|w| w.enabled && w.action.is_some() && w.rect.contains(p))
}

/// The value a slider over `rect` takes with the pointer at `x`: its range spread over the
/// track (the thumb's half-width in from each end), in whole steps.
pub(super) fn slider_value(rect: Rect, x: f64, min: f64, max: f64) -> f64 {
    let inset = (rect.height / 2.0).min(rect.width / 2.0);
    let span = (rect.width - 2.0 * inset).max(1.0);
    let t = ((x - rect.x - inset) / span).clamp(0.0, 1.0);
    (min + t * (max - min)).round().clamp(min, max)
}

/// Where a slider's thumb centre is for `value`.
pub(super) fn slider_thumb_x(rect: Rect, value: f64, min: f64, max: f64) -> f64 {
    let inset = (rect.height / 2.0).min(rect.width / 2.0);
    let span = (rect.width - 2.0 * inset).max(1.0);
    let t = if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    rect.x + inset + t * span
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenpaste_core::settings::app_settings::AppSettings;

    fn state<'a>(tool: Tool, d: &'a ToolDefaults, exporting: Option<f64>) -> State<'a> {
        State {
            playing: false,
            readout: "00:00.0 / 00:01.0".to_owned(),
            tool,
            can_undo: false,
            can_redo: true,
            defaults: d,
            custom: &[],
            format: RecordingFormat::Mp4,
            exporting,
            undo_hotkey: "Ctrl+Z",
            redo_hotkey: "Ctrl+Y",
        }
    }

    #[test]
    fn sliders_map_the_track_to_whole_values() {
        let r = Rect::new(100.0, 0.0, 120.0, 20.0);
        assert_eq!(slider_value(r, 0.0, 1.0, 20.0), 1.0);
        assert_eq!(slider_value(r, 500.0, 1.0, 20.0), 20.0);
        assert_eq!(slider_value(r, 160.0, 0.0, 10.0), 5.0);
        assert_eq!(slider_thumb_x(r, 5.0, 0.0, 10.0), 160.0);
        assert_eq!(slider_thumb_x(r, 99.0, 0.0, 10.0), 210.0);
    }

    #[test]
    fn rows_stack_under_the_preview_and_fit_the_widest_row() {
        let g = Geometry::new(1.0, Size::new(420.0, 200.0), Size::new(160.0, 90.0));
        assert_eq!(g.preview.y, MARGIN);
        assert!(g.transport.y > g.preview.bottom());
        assert!(g.bottom.bottom() < g.client.height);
        assert!(g.client.width >= 420.0 + 2.0 * MARGIN);
        assert!(g.preview.contains_rect(&g.video));
        let d = ToolDefaults::from_settings(&AppSettings::default());
        for tool in [Tool::Text, Tool::Shape, Tool::Line] {
            let widgets = g.widgets(&state(tool, &d, None));
            assert!(
                widgets
                    .iter()
                    .all(|w| w.rect.right() <= g.client.width - MARGIN + 1.0),
                "{tool:?} overflows"
            );
        }
    }

    #[test]
    fn exporting_swaps_the_buttons_for_progress_and_locks_the_tools() {
        let g = Geometry::new(1.0, Size::new(600.0, 400.0), Size::new(600.0, 400.0));
        let d = ToolDefaults::from_settings(&AppSettings::default());
        let idle = g.widgets(&state(Tool::None, &d, None));
        assert!(
            idle.iter()
                .any(|w| w.action == Some(Action::Save) && w.emphasis)
        );
        let busy = g.widgets(&state(Tool::None, &d, Some(0.4)));
        assert!(!busy.iter().any(|w| w.action == Some(Action::Save)));
        assert!(busy.iter().any(|w| w.action == Some(Action::CancelExport)));
        assert!(
            busy.iter()
                .any(|w| matches!(w.look, Look::Progress(p) if p == 0.4))
        );
        let text_tool = busy
            .iter()
            .position(|w| w.action == Some(Action::Tool(Tool::Text)));
        assert!(text_tool.is_some_and(|i| !busy[i].enabled));
        // Disabled widgets are not hit.
        let undo = idle.iter().find(|w| w.action == Some(Action::Undo));
        assert!(undo.is_some_and(|w| hit(&idle, w.rect.center()).is_none()));
    }

    #[test]
    fn the_chosen_colour_and_tool_show_as_active() {
        let g = Geometry::new(1.0, Size::new(600.0, 400.0), Size::new(600.0, 400.0));
        let mut d = ToolDefaults::from_settings(&AppSettings::default());
        d.line_color = PALETTE[2].with_alpha(0x80);
        let widgets = g.widgets(&state(Tool::Line, &d, None));
        let active: Vec<&Widget> = widgets
            .iter()
            .filter(|w| matches!(w.look, Look::Swatch(_)) && w.active)
            .collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].action, Some(Action::Color(PALETTE[2])));
        assert!(
            widgets
                .iter()
                .any(|w| w.action == Some(Action::Tool(Tool::Line)) && w.active)
        );
    }
}
