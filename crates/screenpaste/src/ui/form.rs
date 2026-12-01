//! A window's controls: their fonts and colours at the window's DPI and theme, where the
//! layout puts them, and the scrolling body some windows keep between a fixed top and a
//! fixed footer. Each settings window owns one [`Form`] and passes it its messages first
//! ([`Form::handle`]); control creation and values are in `controls.rs`.

use std::collections::{HashMap, HashSet};

use screenpaste_core::geom::PixelRect;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DrawTextW, GetDC, GetTextMetricsW, HFONT, HGDIOBJ,
    ReleaseDC, SelectObject, TEXTMETRICW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetClientRect, SM_CXVSCROLL,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetWindowPos,
    WM_SETFONT,
};

use super::layout::{self, Cell, Item, Width};
use super::theme::{self, Brushes, Fonts, Look, Palette};
use crate::app;
use crate::win;

mod events;

/// The kind of a control: its font, colours, dark style and standard height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Label,
    /// A section header (bold, accent).
    Header,
    /// A group name inside a section (semibold).
    Group,
    /// A muted note under a row.
    Hint,
    /// A warning (a key used twice).
    Warning,
    /// The About window's name.
    Title,
    /// A progress line in the accent colour ("Downloading...").
    Status,
    Button,
    Check,
    Combo,
    Edit,
    /// A read-only field that reads a key (`keys.rs`).
    KeyBox,
    Slider,
    Link,
    /// Read-only multi-line text (release notes).
    Notes,
}

impl Kind {
    fn look(self) -> Look {
        match self {
            Kind::Button | Kind::Check => Look::Explorer,
            Kind::Combo | Kind::Edit | Kind::KeyBox | Kind::Notes => Look::Cfd,
            _ => Look::Plain,
        }
    }

    fn font(self, fonts: &Fonts) -> HFONT {
        match self {
            Kind::Header => fonts.header,
            Kind::Group => fonts.group,
            Kind::Hint | Kind::Warning => fonts.small,
            Kind::Title => fonts.title,
            _ => fonts.normal,
        }
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Kind::Label
                | Kind::Header
                | Kind::Group
                | Kind::Hint
                | Kind::Warning
                | Kind::Title
                | Kind::Status
        )
    }
}

/// Where a control lives: on the window, or in its scrolling body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Top,
    Body,
}

pub(super) struct Control {
    pub hwnd: HWND,
    pub kind: Kind,
    pub part: Part,
}

/// Where [`Form::place`] puts a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// Centred on the work area of its monitor (WPF `CenterScreen`).
    Screen,
    /// Centred over another window (WPF `CenterOwner`).
    Over(HWND),
    /// Where it is (its top-left kept), after a DPI change.
    Here,
}

/// Padding around a window's content, in DIPs.
const PAD: f64 = 16.0;
/// The label column of a row, in DIPs (C# `LabelWidth`).
pub const LABEL_WIDTH: f64 = 170.0;
/// The drop-down list of a combo box, in DIPs.
const DROP_DOWN: f64 = 260.0;

pub struct Form {
    pub hwnd: HWND,
    pub(super) body: Option<HWND>,
    dpi: u32,
    pub(super) fonts: Fonts,
    pub(super) palette: Palette,
    brushes: Brushes,
    pub(super) controls: Vec<Control>,
    /// Where each placed control goes (body controls without the scroll).
    placed: HashMap<isize, PixelRect>,
    /// Controls whose text shows in the warning colour (a key used twice).
    flagged: HashSet<isize>,
    scroll: i32,
    content: i32,
    viewport: i32,
    line: i32,
    last_focus: Option<HWND>,
    pub(super) tooltip: Option<HWND>,
    pub(super) next_id: i32,
}

impl Form {
    /// A form on `hwnd`; `scrolls` gives it a scrolling body.
    pub fn new(hwnd: HWND, scrolls: bool) -> windows::core::Result<Form> {
        // SAFETY: reading the DPI of our own window.
        let dpi = match unsafe { GetDpiForWindow(hwnd) } {
            0 => 96,
            d => d,
        };
        let palette = Palette::for_setting(&app::settings().theme);
        win::style_title_bar(hwnd, palette.dark);
        let body = if scrolls {
            Some(super::controls::create_body(hwnd, palette.dark)?)
        } else {
            None
        };
        let fonts = Fonts::new(dpi);
        let line = line_height(hwnd, fonts.normal);
        Ok(Form {
            hwnd,
            body,
            dpi,
            fonts,
            brushes: Brushes::new(&palette),
            palette,
            controls: Vec::new(),
            placed: HashMap::new(),
            flagged: HashSet::new(),
            scroll: 0,
            content: 0,
            viewport: 0,
            line,
            last_focus: None,
            tooltip: None,
            next_id: 1000,
        })
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The window background brush (owned by the form).
    pub fn window_brush(&self) -> windows::Win32::Graphics::Gdi::HBRUSH {
        self.brushes.window
    }

    /// `dip` device-independent pixels at the window's DPI.
    pub fn px(&self, dip: f64) -> i32 {
        (dip * self.dpi as f64 / 96.0).round() as i32
    }

    pub(super) fn parent_of(&self, part: Part) -> HWND {
        match part {
            Part::Body => self.body.unwrap_or(self.hwnd),
            Part::Top => self.hwnd,
        }
    }

    pub(super) fn add_control(&mut self, hwnd: HWND, kind: Kind, part: Part) {
        let font = kind.font(&self.fonts);
        // SAFETY: setting the font of our own new control.
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
        }
        theme::style_control(hwnd, kind.look(), self.palette.dark);
        self.controls.push(Control { hwnd, kind, part });
    }

    fn kind_of(&self, hwnd: HWND) -> Option<Kind> {
        self.controls
            .iter()
            .find(|c| c.hwnd == hwnd)
            .map(|c| c.kind)
    }

    /// Show a control's text in the warning colour, or back in the normal one.
    pub fn set_flagged(&mut self, hwnd: HWND, flagged: bool) {
        let changed = if flagged {
            self.flagged.insert(hwnd.0 as isize)
        } else {
            self.flagged.remove(&(hwnd.0 as isize))
        };
        if changed {
            super::controls::invalidate(hwnd);
        }
    }

    // ------------------------------------------------------------------ items ---

    /// The standard height of a control of `kind`, in pixels.
    pub fn height(&self, kind: Kind) -> i32 {
        match kind {
            Kind::Edit | Kind::KeyBox | Kind::Combo => self.line + self.px(9.0),
            Kind::Button => self.line + self.px(10.0),
            Kind::Check => self.line + self.px(4.0),
            Kind::Slider => self.px(28.0),
            _ => self.line + self.px(2.0),
        }
    }

    fn cell(&self, hwnd: HWND, width: Width) -> Cell<HWND> {
        let kind = self.kind_of(hwnd).unwrap_or(Kind::Label);
        Cell {
            id: hwnd,
            width,
            height: self.height(kind),
            gap: self.px(6.0),
        }
    }

    pub fn fixed(&self, hwnd: HWND, dip: f64) -> Cell<HWND> {
        self.cell(hwnd, Width::Fixed(self.px(dip)))
    }

    pub fn fill(&self, hwnd: HWND) -> Cell<HWND> {
        self.cell(hwnd, Width::Fill)
    }

    pub fn natural(&self, hwnd: HWND) -> Cell<HWND> {
        self.cell(hwnd, Width::Natural)
    }

    /// `cell` with `dip` before it instead of the standard gap.
    pub fn gap(&self, cell: Cell<HWND>, dip: f64) -> Cell<HWND> {
        Cell {
            gap: self.px(dip),
            ..cell
        }
    }

    /// Text across the width, spaced as its kind is (a header has room above it).
    pub fn text(&self, hwnd: HWND) -> Item<HWND> {
        let (above, below) = match self.kind_of(hwnd) {
            Some(Kind::Header) => (12.0, 6.0),
            Some(Kind::Group) => (8.0, 2.0),
            Some(Kind::Hint) => (0.0, 4.0),
            Some(Kind::Warning) => (6.0, 0.0),
            _ => (0.0, 0.0),
        };
        self.text_spaced(hwnd, above, below)
    }

    pub fn text_spaced(&self, hwnd: HWND, above: f64, below: f64) -> Item<HWND> {
        Item::Text {
            id: hwnd,
            above: self.px(above),
            below: self.px(below),
        }
    }

    /// A row with the standard label column.
    pub fn row(&self, label: Option<HWND>, cells: Vec<Cell<HWND>>) -> Item<HWND> {
        self.row_w(label, LABEL_WIDTH, cells)
    }

    pub fn row_w(&self, label: Option<HWND>, label_dip: f64, cells: Vec<Cell<HWND>>) -> Item<HWND> {
        Item::Row {
            label,
            label_width: self.px(label_dip),
            cells,
            above: self.px(3.0),
            below: self.px(3.0),
        }
    }

    pub fn buttons(&self, left: &[HWND], right: &[HWND], above: f64) -> Item<HWND> {
        let cells = |list: &[HWND]| list.iter().map(|&h| self.natural(h)).collect();
        Item::Buttons {
            left: cells(left),
            right: cells(right),
            above: self.px(above),
        }
    }

    pub fn space(&self, dip: f64) -> Item<HWND> {
        Item::Space(self.px(dip))
    }

    /// A control's natural width and its height when at most `max` wide.
    fn measure(&self, hwnd: HWND, max: i32) -> (i32, i32) {
        let Some(kind) = self.kind_of(hwnd) else {
            return (max, self.line);
        };
        match kind {
            k if k.is_text() => text_extent(hwnd, k.font(&self.fonts), max),
            Kind::Button => {
                let (w, _) = text_extent(hwnd, self.fonts.normal, max);
                ((w + self.px(24.0)).max(self.px(76.0)), self.height(kind))
            }
            Kind::Check => {
                let (w, _) = text_extent(hwnd, self.fonts.normal, max);
                (w + self.px(22.0), self.height(kind))
            }
            Kind::Link => super::controls::link_size(hwnd, max),
            Kind::Notes => {
                // Wrapped beside a scroll bar, with the edge; at most 220 DIPs (C# MaxHeight).
                let (_, h) = text_extent(hwnd, self.fonts.normal, max - self.px(28.0));
                (max, (h + self.px(10.0)).min(self.px(220.0)))
            }
            _ => (max, self.height(kind)),
        }
    }

    // ----------------------------------------------------------------- layout ---

    fn client(&self) -> (i32, i32) {
        let mut rc = RECT::default();
        // SAFETY: reading our own client rectangle.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    fn scrollbar_width(&self) -> i32 {
        // SAFETY: a system metric at the window's DPI.
        unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, self.dpi) }
    }

    /// The client height that shows everything at client width `width`.
    pub fn natural_height(
        &self,
        top: &[Item<HWND>],
        body: &[Item<HWND>],
        footer: &[Item<HWND>],
        width: i32,
    ) -> i32 {
        let pad = self.px(PAD);
        let measure = |h: HWND, max: i32| self.measure(h, max);
        let inner = width - 2 * pad;
        let (_, top_end) = layout::arrange(top, pad, pad, inner, &measure);
        let (_, body_end) = layout::arrange(body, pad, top_end, inner, &measure);
        let (_, footer_h) = layout::arrange(footer, pad, 0, inner, &measure);
        // A scrolling body keeps padding at its own bottom too.
        let body_pad = if self.body.is_some() { pad } else { 0 };
        body_end + body_pad + footer_h + pad
    }

    /// Place every control: `top` from the top, `footer` against the bottom, `body` between
    /// them (scrolling when the form has a body). Controls left out are hidden.
    pub fn arrange(&mut self, top: &[Item<HWND>], body: &[Item<HWND>], footer: &[Item<HWND>]) {
        let (width, height) = self.client();
        let pad = self.px(PAD);
        let inner = (width - 2 * pad).max(0);
        let measure = |h: HWND, max: i32| self.measure(h, max);

        let (mut placed, top_end) = layout::arrange(top, pad, pad, inner, &measure);
        let (footer_placed, footer_h) = layout::arrange(footer, pad, 0, inner, &measure);
        let footer_top = height - pad - footer_h;
        placed.extend(
            footer_placed
                .into_iter()
                .map(|(h, r)| (h, PixelRect::new(r.x, r.y + footer_top, r.width, r.height))),
        );

        let body_rect = match self.body {
            Some(body_hwnd) => {
                let viewport = (footer_top - top_end).max(0);
                let (mut inside, mut end) = layout::arrange(body, pad, 0, inner, &measure);
                if end + pad > viewport {
                    let narrower = (inner - self.scrollbar_width()).max(0);
                    (inside, end) = layout::arrange(body, pad, 0, narrower, &measure);
                }
                placed.extend(inside);
                Some((
                    body_hwnd,
                    PixelRect::new(0, top_end, width, viewport),
                    end + pad,
                ))
            }
            None => {
                let (inside, _) = layout::arrange(body, pad, top_end, inner, &measure);
                placed.extend(inside);
                None
            }
        };

        self.placed = placed.into_iter().map(|(h, r)| (h.0 as isize, r)).collect();
        if let Some((body, rect, content)) = body_rect {
            self.content = content;
            self.viewport = rect.height;
            self.scroll = self.scroll.clamp(0, (content - rect.height).max(0));
            // SAFETY: moving our own child window.
            unsafe {
                let _ = SetWindowPos(
                    body,
                    None,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            self.update_scrollbar();
        }
        self.apply();
    }

    /// Move every control where `placed` says, showing it; hide the rest.
    fn apply(&self) {
        // A combo box's selection field is as tall as the row (the window height is that
        // and its drop-down list); set only when it changes, as it repaints the box.
        for c in self.controls.iter().filter(|c| c.kind == Kind::Combo) {
            if let Some(r) = self.placed.get(&(c.hwnd.0 as isize)) {
                super::controls::set_field_height(c.hwnd, r.height - 6);
            }
        }
        // One batch per parent: DeferWindowPos wants the windows of a batch to share one.
        let top = self.hwnd;
        self.apply_batch(
            self.controls
                .iter()
                .filter(|c| self.parent_of(c.part) == top),
        );
        if self.body.is_some() {
            self.apply_batch(
                self.controls
                    .iter()
                    .filter(|c| self.parent_of(c.part) != top),
            );
        }
    }

    fn apply_batch<'a>(&self, controls: impl Iterator<Item = &'a Control>) {
        let controls: Vec<&Control> = controls.collect();
        let drop_down = self.px(DROP_DOWN);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: batching moves of our own child windows of one parent; a failed batch is
        // abandoned.
        unsafe {
            let Ok(mut batch) = BeginDeferWindowPos(controls.len() as i32) else {
                return;
            };
            for c in controls {
                let next = match self.placed.get(&(c.hwnd.0 as isize)) {
                    Some(r) => {
                        let y = if c.part == Part::Body && self.body.is_some() {
                            r.y - self.scroll
                        } else {
                            r.y
                        };
                        let h = r.height + if c.kind == Kind::Combo { drop_down } else { 0 };
                        let show = flags | SWP_SHOWWINDOW;
                        DeferWindowPos(batch, c.hwnd, None, r.x, y, r.width, h, show)
                    }
                    None => DeferWindowPos(batch, c.hwnd, None, 0, 0, 0, 0, flags | SWP_HIDEWINDOW),
                };
                match next {
                    Ok(b) => batch = b,
                    Err(e) => {
                        crate::app::log_error(&format!("laying out a window failed: {e}"));
                        return;
                    }
                }
            }
            let _ = EndDeferWindowPos(batch);
        }
    }
}

/// The height of a line of `font`.
fn line_height(hwnd: HWND, font: HFONT) -> i32 {
    // SAFETY: a screen DC borrowed for measuring and released.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let mut tm = TEXTMETRICW::default();
        let _ = GetTextMetricsW(hdc, &mut tm);
        SelectObject(hdc, old);
        ReleaseDC(Some(hwnd), hdc);
        tm.tmHeight.max(1)
    }
}

/// A control's text, wrapped to `max`: its width and height.
fn text_extent(hwnd: HWND, font: HFONT, max: i32) -> (i32, i32) {
    let mut text = theme::window_text(hwnd);
    if text.is_empty() {
        text.push(u16::from(b' '));
    }
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: max.max(1),
        bottom: 0,
    };
    // SAFETY: measuring with a borrowed DC that is released.
    unsafe {
        let hdc = GetDC(Some(hwnd));
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        DrawTextW(
            hdc,
            &mut text,
            &mut rc,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
        ReleaseDC(Some(hwnd), hdc);
    }
    (rc.right - rc.left, rc.bottom - rc.top)
}
