//! The capture tools' defaults (C# `ToolDefaultsWindow.cs`), a group per tool: the sizes,
//! widths, colours, kinds and the magnifier's zoom each capture starts with. They are the
//! values the capture toolbar remembers, so what was last used shows here. Saving writes
//! only what was changed here (`ToolDefaults::merge`), so a capture that closed meanwhile
//! keeps the rest.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::pen_size_step::{self, OPACITY_RANGE, PenSizeRange};
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::{BlurKind, ShapeKind, ToolKind};
use screenpaste_core::geom::PixelRect;
use screenpaste_core::rendering::magnify_geometry::{MAX_ZOOM, MIN_ZOOM};
use screenpaste_core::settings::app_settings::AppSettings;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawFocusRect, FrameRect, HGDIOBJ,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_OWNERDRAW, CBN_SELCHANGE, GetWindowRect, MINMAXINFO, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM, WM_GETMINMAXINFO, WM_HSCROLL, WM_SIZE, WS_TABSTOP,
};
use windows::core::{Result, w};

use super::color_picker::{self, Picked};
use super::controls::{self, Choice, IDCANCEL, IDOK};
use super::form::{At, Form, Kind, Part};
use super::layout::{Cell, Item};
use super::{Frame, SIZE_MINIMIZED, WM_UI_PICKED, Which, WindowRef, spectrum, theme};
use crate::app;
use crate::win::window::{ClassSpec, Handler};

mod bindings;

use bindings::{Check, CheckSpec, Pick, Slider, Swatch, installed_fonts, round6};

const SLIDER_WIDTH: f64 = 220.0;
const READOUT_WIDTH: f64 = 52.0;
const SWATCH_WIDTH: f64 = 64.0;
const SIZE: (f64, f64) = (560.0, 720.0);
const MIN_SIZE: (f64, f64) = (480.0, 400.0);
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.ToolDefaults");

/// Open the tool defaults over `owner` (the settings window), or bring the open one forward.
pub fn open(owner: HWND) {
    if super::activate_existing(Which::ToolDefaults) {
        return;
    }
    if let Err(e) = try_open(owner) {
        app::log_error(&format!("opening the tool defaults failed: {e}"));
    }
}

fn try_open(owner: HWND) -> Result<()> {
    let handler = Rc::new(RefCell::new(ToolDefaultsWindow { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &loc::t("tooldef.title"),
            resizable: true,
            topmost: false,
            tool: false,
            owner: Some(owner),
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd, owner) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.save;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::ToolDefaults, hwnd);
    super::show(hwnd, Some(focus));
    Ok(())
}

struct ToolDefaultsWindow {
    ui: Option<Ui>,
}

enum Line {
    Text(HWND),
    Row(Option<HWND>, Vec<(HWND, CellWidth)>),
}

#[derive(Clone, Copy)]
enum CellWidth {
    Fixed(f64),
    Natural,
}

struct Ui {
    form: Form,
    hint: HWND,
    lines: Vec<Line>,
    sliders: Vec<Slider>,
    checks: Vec<Check>,
    picks: Vec<Pick>,
    swatches: Vec<Swatch>,
    reset_all: HWND,
    save: HWND,
    cancel: HWND,
    start: ToolDefaults,
    values: ToolDefaults,
}

impl Ui {
    fn build(hwnd: HWND, owner: HWND) -> Result<Ui> {
        let mut form = Form::new(hwnd, true)?;
        let hint = form.static_text(Part::Top, Kind::Hint, &loc::t("set.annotationHint"))?;
        let reset_all = form.button(Part::Top, &loc::t("tooldef.resetAll"), None)?;
        let save = form.button(Part::Top, &loc::t("common.save"), Some(IDOK))?;
        let cancel = form.button(Part::Top, &loc::t("common.cancel"), Some(IDCANCEL))?;
        let start = ToolDefaults::from_settings(&app::settings());
        let mut ui = Ui {
            form,
            hint,
            lines: Vec::new(),
            sliders: Vec::new(),
            checks: Vec::new(),
            picks: Vec::new(),
            swatches: Vec::new(),
            reset_all,
            save,
            cancel,
            values: start.clone(),
            start,
        };
        ui.add_groups()?;
        ui.show();
        let (w, h) = (ui.form.px(SIZE.0), ui.form.px(SIZE.1));
        ui.form.place(w, h, At::Over(owner));
        ui.relayout();
        Ok(ui)
    }

    fn add_groups(&mut self) -> Result<()> {
        self.group("tool.marker")?;
        self.size_slider(
            "lbl.width",
            ToolKind::MarkerPen,
            |d| d.pen_width,
            |d, v| d.pen_width = v,
        )?;
        self.opacity_slider(
            |d| d.pen_opacity * 100.0,
            |d, v| d.pen_opacity = round6(v / 100.0),
        )?;
        self.swatch(Swatch::Pen {
            hwnd: HWND::default(),
            get: |d| (d.pen_color, d.pen_opacity),
            set: |d, c, o| (d.pen_color, d.pen_opacity) = (c, o),
        })?;

        self.group("tool.highlighter")?;
        self.size_slider(
            "lbl.width",
            ToolKind::Highlighter,
            |d| d.highlighter_width,
            |d, v| d.highlighter_width = v,
        )?;
        self.opacity_slider(
            |d| d.highlighter_opacity * 100.0,
            |d, v| d.highlighter_opacity = round6(v / 100.0),
        )?;
        self.swatch(Swatch::Pen {
            hwnd: HWND::default(),
            get: |d| (d.highlighter_color, d.highlighter_opacity),
            set: |d, c, o| (d.highlighter_color, d.highlighter_opacity) = (c, o),
        })?;

        self.group("tool.text")?;
        self.font_row()?;
        self.size_slider(
            "lbl.size",
            ToolKind::Text,
            |d| d.text_size,
            |d, v| d.text_size = v,
        )?;
        self.checks_row(
            "lbl.style",
            &[
                ("style.bold", |d| d.text_bold, |d, v| d.text_bold = v),
                ("style.italic", |d| d.text_italic, |d, v| d.text_italic = v),
                (
                    "style.strike",
                    |d| d.text_strikethrough,
                    |d, v| d.text_strikethrough = v,
                ),
            ],
        )?;
        self.alpha_swatch(|d| d.text_color, |d, c| d.text_color = c)?;

        self.group("tool.shape")?;
        self.pick(
            "lbl.shape",
            SHAPES,
            |d| d.shape_kind.name().to_owned(),
            |d, v| d.shape_kind = ShapeKind::parse(v).unwrap_or(d.shape_kind),
        )?;
        self.pick(
            "lbl.style",
            &[("false", "style.outline"), ("true", "style.fill")],
            |d| d.shape_filled.to_string(),
            |d, v| d.shape_filled = v == "true",
        )?;
        self.size_slider(
            "lbl.lineWidth",
            ToolKind::Shape,
            |d| d.shape_width,
            |d, v| d.shape_width = v,
        )?;
        self.alpha_swatch(|d| d.shape_color, |d, c| d.shape_color = c)?;
        self.note("tooldef.numberColor")?;

        self.group("tool.line")?;
        self.size_slider(
            "lbl.lineWidth",
            ToolKind::Line,
            |d| d.line_width,
            |d, v| d.line_width = v,
        )?;
        self.checks_row(
            "lbl.arrows",
            &[
                (
                    "line.arrowStart",
                    |d| d.line_arrow_start,
                    |d, v| d.line_arrow_start = v,
                ),
                (
                    "line.arrowEnd",
                    |d| d.line_arrow_end,
                    |d, v| d.line_arrow_end = v,
                ),
            ],
        )?;
        self.alpha_swatch(|d| d.line_color, |d, c| d.line_color = c)?;

        self.group("tool.blur")?;
        self.pick(
            "lbl.type",
            &[("Gaussian", "lbl.gaussian"), ("Mosaic", "lbl.mosaic")],
            |d| d.blur_kind.name().to_owned(),
            |d, v| d.blur_kind = BlurKind::parse(v).unwrap_or(d.blur_kind),
        )?;
        self.size_slider(
            "tooldef.gaussian",
            ToolKind::Blur,
            |d| d.gaussian_strength,
            |d, v| d.gaussian_strength = v,
        )?;
        self.size_slider(
            "tooldef.mosaic",
            ToolKind::Blur,
            |d| d.mosaic_strength,
            |d, v| d.mosaic_strength = v,
        )?;

        self.group("tool.magnify")?;
        self.pick(
            "lbl.shape",
            SHAPES,
            |d| d.magnify_shape.name().to_owned(),
            |d, v| d.magnify_shape = ShapeKind::parse(v).unwrap_or(d.magnify_shape),
        )?;
        self.slider(
            "lbl.zoom",
            PenSizeRange::new(MIN_ZOOM, MAX_ZOOM, 0.1),
            |v| format!("{v:.1}×"),
            |d| d.magnify_zoom,
            |d, v| d.magnify_zoom = v,
        )?;
        self.size_slider(
            "lbl.border",
            ToolKind::Magnify,
            |d| d.magnify_border_width,
            |d, v| d.magnify_border_width = v,
        )?;
        self.alpha_swatch(
            |d| d.magnify_border_color,
            |d, c| d.magnify_border_color = c,
        )?;
        self.checks_row(
            "",
            &[
                (
                    "magnify.connector",
                    |d| d.magnify_connector,
                    |d, v| d.magnify_connector = v,
                ),
                (
                    "magnify.shadow",
                    |d| d.magnify_shadow,
                    |d, v| d.magnify_shadow = v,
                ),
                (
                    "magnify.smooth",
                    |d| d.magnify_smooth,
                    |d, v| d.magnify_smooth = v,
                ),
                (
                    "magnify.withAnnotations",
                    |d| d.magnify_include_annotations,
                    |d, v| d.magnify_include_annotations = v,
                ),
            ],
        )?;

        self.group("tool.number")?;
        self.size_slider(
            "lbl.size",
            ToolKind::Number,
            |d| d.number_size,
            |d, v| d.number_size = v,
        )?;
        self.group("tool.eraser")?;
        self.size_slider(
            "lbl.size",
            ToolKind::Eraser,
            |d| d.eraser_width,
            |d, v| d.eraser_width = v,
        )
    }

    // ------------------------------------------------------------------ rows ---

    fn group(&mut self, key: &str) -> Result<()> {
        let h = self
            .form
            .static_text(Part::Body, Kind::Header, &loc::t(key))?;
        self.lines.push(Line::Text(h));
        Ok(())
    }

    fn note(&mut self, key: &str) -> Result<()> {
        let h = self
            .form
            .static_text(Part::Body, Kind::Hint, &loc::t(key))?;
        self.lines.push(Line::Text(h));
        Ok(())
    }

    fn label(&mut self, key: &str) -> Result<Option<HWND>> {
        if key.is_empty() {
            return Ok(None);
        }
        self.form.label(Part::Body, &loc::t(key)).map(Some)
    }

    /// A width or size, within the tool's toolbar slider (`pen_size_step::range_of`).
    fn size_slider(
        &mut self,
        key: &str,
        tool: ToolKind,
        get: fn(&ToolDefaults) -> f64,
        set: fn(&mut ToolDefaults, f64),
    ) -> Result<()> {
        let range = pen_size_step::range_of(tool).unwrap_or(PenSizeRange::new(1.0, 40.0, 1.0));
        self.slider(key, range, |v| format!("{v:.0}"), get, set)
    }

    /// A pen's opacity, shown in percent.
    fn opacity_slider(
        &mut self,
        get: fn(&ToolDefaults) -> f64,
        set: fn(&mut ToolDefaults, f64),
    ) -> Result<()> {
        let r = OPACITY_RANGE;
        let range = PenSizeRange::new(r.min * 100.0, r.max * 100.0, r.step * 100.0);
        self.slider("lbl.opacity", range, |v| format!("{v:.0}%"), get, set)
    }

    fn slider(
        &mut self,
        key: &str,
        range: PenSizeRange,
        format: fn(f64) -> String,
        get: fn(&ToolDefaults) -> f64,
        set: fn(&mut ToolDefaults, f64),
    ) -> Result<()> {
        let label = self.label(key)?;
        let steps = ((range.max - range.min) / range.step).round() as i32;
        let hwnd = self.form.slider(Part::Body, 0, steps, 0)?;
        let readout = self.form.label(Part::Body, "")?;
        self.lines.push(Line::Row(
            label,
            vec![
                (hwnd, CellWidth::Fixed(SLIDER_WIDTH)),
                (readout, CellWidth::Fixed(READOUT_WIDTH)),
            ],
        ));
        self.sliders.push(Slider {
            hwnd,
            readout,
            range,
            format,
            get,
            set,
        });
        Ok(())
    }

    /// A few on/off options side by side.
    fn checks_row(&mut self, key: &str, checks: &[CheckSpec]) -> Result<()> {
        let label = self.label(key)?;
        let mut cells = Vec::new();
        for &(text, get, set) in checks {
            let hwnd = self.form.check(Part::Body, &loc::t(text), false)?;
            cells.push((hwnd, CellWidth::Natural));
            self.checks.push(Check { hwnd, get, set });
        }
        self.lines.push(Line::Row(label, cells));
        Ok(())
    }

    /// One value of a few (outline or fill, a blur kind), by its settings name.
    fn pick(
        &mut self,
        key: &str,
        items: &[(&str, &str)],
        get: fn(&ToolDefaults) -> String,
        set: fn(&mut ToolDefaults, &str),
    ) -> Result<()> {
        let label = self.label(key)?;
        let items = items
            .iter()
            .map(|(v, t)| ((*v).to_owned(), loc::t(t)))
            .collect();
        let choice = Choice::new(&mut self.form, Part::Body, items, |_| false)?;
        self.lines.push(Line::Row(
            label,
            vec![(choice.hwnd, CellWidth::Fixed(180.0))],
        ));
        self.picks.push(Pick {
            choice,
            get,
            set,
            open_list: false,
        });
        Ok(())
    }

    /// The text tool's font: the installed ones, and the saved one if it is not installed.
    fn font_row(&mut self) -> Result<()> {
        let label = self.label("lbl.font")?;
        let fonts = installed_fonts(self.form.hwnd);
        let choice = Choice::new(&mut self.form, Part::Body, fonts, |_| false)?;
        self.lines.push(Line::Row(
            label,
            vec![(choice.hwnd, CellWidth::Fixed(220.0))],
        ));
        self.picks.push(Pick {
            choice,
            get: |d| d.text_font.clone(),
            set: |d, v| d.text_font = v.to_owned(),
            open_list: true,
        });
        Ok(())
    }

    fn swatch(&mut self, mut swatch: Swatch) -> Result<()> {
        let hwnd = self.form.create(
            Part::Body,
            Kind::Button,
            w!("BUTTON"),
            "",
            (BS_OWNERDRAW as u32 | WS_TABSTOP.0, Default::default()),
            None,
        )?;
        self.form.tooltip(hwnd, &loc::t("color.more"))?;
        match &mut swatch {
            Swatch::Pen { hwnd: h, .. } | Swatch::Alpha { hwnd: h, .. } => *h = hwnd,
        }
        let label = self.label("lbl.color")?;
        self.lines.push(Line::Row(
            label,
            vec![(hwnd, CellWidth::Fixed(SWATCH_WIDTH))],
        ));
        self.swatches.push(swatch);
        Ok(())
    }

    /// A colour whose alpha is its opacity (text, shapes, lines, the magnifier's border).
    fn alpha_swatch(
        &mut self,
        get: fn(&ToolDefaults) -> Color,
        set: fn(&mut ToolDefaults, Color),
    ) -> Result<()> {
        self.swatch(Swatch::Alpha {
            hwnd: HWND::default(),
            get,
            set,
        })
    }

    // ---------------------------------------------------------------- values ---

    /// A control changed a value: keep it, and let every control catch up (a pen's colour
    /// picker also sets its opacity).
    fn change(&mut self, next: ToolDefaults) {
        if next != self.values {
            self.values = next;
            self.show();
        }
    }

    fn show(&mut self) {
        let d = &self.values;
        for s in &self.sliders {
            s.show(d);
        }
        for c in &self.checks {
            controls::set_checked(c.hwnd, (c.get)(d));
        }
        for p in &mut self.picks {
            let value = (p.get)(d);
            if !p.open_list {
                p.choice.select(&value);
            } else if !p.choice.select_by(|f| f.eq_ignore_ascii_case(&value)) {
                // The saved font is not installed: it is shown first, as it is.
                p.choice.insert_first(value.clone(), &value);
                p.choice.select(&value);
            }
        }
        for s in &self.swatches {
            controls::invalidate(s.hwnd());
        }
    }

    fn relayout(&mut self) {
        let f = &self.form;
        let top = [f.text_spaced(self.hint, 0.0, 8.0)];
        let body: Vec<Item<HWND>> = self
            .lines
            .iter()
            .map(|line| match line {
                Line::Text(h) => f.text(*h),
                Line::Row(label, cells) => {
                    let cells: Vec<Cell<HWND>> = cells
                        .iter()
                        .map(|&(h, width)| match width {
                            CellWidth::Fixed(dip) => f.fixed(h, dip),
                            CellWidth::Natural => f.gap(f.natural(h), 14.0),
                        })
                        .collect();
                    f.row(*label, cells)
                }
            })
            .collect();
        let footer = [f.buttons(&[self.reset_all], &[self.save, self.cancel], 8.0)];
        self.form.arrange(&top, &body, &footer);
    }

    /// Write what was changed here into the settings and save them.
    fn save(&self) {
        app::update_settings(|s| {
            let current = ToolDefaults::from_settings(s);
            ToolDefaults::merge(&self.start, &self.values, &current).write_to(s);
        });
    }

    fn on_command(&mut self, hwnd: HWND, code: u32, from: HWND) {
        if code == CBN_SELCHANGE {
            let mut next = self.values.clone();
            if let Some(p) = self.picks.iter().find(|p| p.choice.hwnd == from) {
                if let Some(v) = p.choice.value() {
                    (p.set)(&mut next, v);
                }
            }
            self.change(next);
            return;
        }
        if code != BN_CLICKED {
            return;
        }
        if from == self.reset_all {
            self.change(ToolDefaults::from_settings(&AppSettings::default()));
        } else if let Some(c) = self.checks.iter().find(|c| c.hwnd == from) {
            let mut next = self.values.clone();
            (c.set)(&mut next, controls::is_checked(from));
            self.change(next);
        } else if let Some(i) = self.swatches.iter().position(|s| s.hwnd() == from) {
            self.pick_color(hwnd, i);
        }
    }

    fn on_slider(&mut self, from: HWND) {
        if let Some(s) = self
            .sliders
            .iter()
            .find(|s| s.hwnd == from && s.moved(&self.values))
        {
            let v = s.value();
            controls::set_text(s.readout, &(s.format)(v));
            let mut next = self.values.clone();
            (s.set)(&mut next, v);
            self.change(next);
        }
    }

    /// Open the colour picker under swatch `index`; the pick comes back as WM_UI_PICKED.
    fn pick_color(&self, hwnd: HWND, index: usize) {
        let swatch = &self.swatches[index];
        let (rgb, opacity) = swatch.rgb_opacity(&self.values);
        let mut rc = RECT::default();
        // SAFETY: reading our own control's screen rectangle.
        unsafe {
            let _ = GetWindowRect(swatch.hwnd(), &mut rc);
        }
        let to = WindowRef::of(hwnd);
        color_picker::open(
            color_picker::Request {
                rgb,
                opacity,
                anchor: Some(PixelRect::from_ltrb(rc.left, rc.top, rc.right, rc.bottom)),
                owner: Some(hwnd),
                remember: false,
            },
            Box::new(move |picked| {
                if let Some(p) = picked {
                    to.post(WM_UI_PICKED, (index, p));
                }
            }),
        );
    }

    fn picked(&mut self, index: usize, p: Picked) {
        if let Some(swatch) = self.swatches.get(index) {
            let mut next = self.values.clone();
            swatch.apply(&mut next, p.rgb, p.opacity);
            self.change(next);
        }
    }

    /// Paint a swatch: its colour over a checkerboard, a border, and the focus.
    fn draw_swatch(&self, item: &DRAWITEMSTRUCT) {
        let Some(swatch) = self.swatches.iter().find(|s| s.hwnd() == item.hwndItem) else {
            return;
        };
        let (rgb, opacity) = swatch.rgb_opacity(&self.values);
        let color = rgb.with_alpha((opacity * 255.0).round() as u8);
        let rc = item.rcItem;
        let (w, h) = ((rc.right - rc.left) as usize, (rc.bottom - rc.top) as usize);
        let cell = self.form.px(4.0).max(1) as usize;
        let p = self.form.palette();
        let border = theme::mix(p.window, p.text, 0.4);
        // SAFETY: painting into the DC the owner-drawn button handed us; the brush is freed.
        unsafe {
            color_picker::blit(item.hDC, &rc, &spectrum::swatch_pixels(color, w, h, cell));
            let brush = CreateSolidBrush(theme::colorref(border));
            FrameRect(item.hDC, &rc, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                let inner = RECT {
                    left: rc.left + 3,
                    top: rc.top + 3,
                    right: rc.right - 3,
                    bottom: rc.bottom - 3,
                };
                let _ = DrawFocusRect(item.hDC, &inner);
            }
        }
    }
}

const SHAPES: &[(&str, &str)] = &[
    ("Rectangle", "shape.rect"),
    ("RoundedRectangle", "shape.rounded"),
    ("Ellipse", "shape.ellipse"),
];

impl Handler for ToolDefaultsWindow {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (id, code) = super::command_of(wparam);
                if id == IDOK {
                    ui.save();
                    close(hwnd);
                } else if id == IDCANCEL {
                    close(hwnd);
                } else if lparam.0 != 0 {
                    ui.on_command(hwnd, code, HWND(lparam.0 as _));
                }
            }
            WM_HSCROLL => ui.on_slider(HWND(lparam.0 as _)),
            WM_DRAWITEM => {
                // SAFETY: WM_DRAWITEM's lParam points to a DRAWITEMSTRUCT.
                ui.draw_swatch(unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) });
                return Some(LRESULT(1));
            }
            m if m == WM_UI_PICKED => {
                // SAFETY: WM_UI_PICKED is only posted by `pick_color` with this type.
                let picked = unsafe { super::take_posted::<(usize, Picked)>(lparam) };
                ui.picked(picked.0, picked.1);
            }
            // Minimized, the client area is empty: nothing to lay out.
            WM_SIZE if wparam.0 != SIZE_MINIMIZED => ui.relayout(),
            WM_GETMINMAXINFO => {
                // SAFETY: WM_GETMINMAXINFO's lParam points to a MINMAXINFO to fill in.
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let (w, h) = ui
                    .form
                    .window_size(ui.form.px(MIN_SIZE.0), ui.form.px(MIN_SIZE.1));
                info.ptMinTrackSize.x = w;
                info.ptMinTrackSize.y = h;
            }
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                ui.relayout();
            }
            WM_CLOSE => close(hwnd),
            WM_DESTROY => {
                super::unregister(Which::ToolDefaults, hwnd);
                return None;
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn close(hwnd: HWND) {
    super::unregister(Which::ToolDefaults, hwnd);
    super::destroy(hwnd);
}
