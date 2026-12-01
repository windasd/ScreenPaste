//! The colour picker (C# `ColorPickerWindow.cs`): a saturation/value square and a hue bar to
//! pick from, the custom swatches (`CustomColors`, at most 8; right-click one to remove it),
//! a hex field, an opacity slider, and a preview of the colour before and after over a
//! checkerboard. It anchors below a toolbar (or above it when there is no room below).
//!
//! It is modeless, so it can be opened from inside a window handler: [`open`] returns at
//! once and the result comes to a callback. While it is open its owner is disabled, as a
//! modal dialog's would be.

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::custom_colors;
use screenpaste_core::geom::PixelRect;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap,
    CreateCompatibleDC, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    Ellipse, EndPaint, FillRect, FrameRect, GetStockObject, HDC, HGDIOBJ, InvalidateRect,
    NULL_BRUSH, PAINTSTRUCT, PS_SOLID, SRCCOPY, SelectObject, SetDIBitsToDevice,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    EN_CHANGE, GetClientRect, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_HSCROLL, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETFONT,
};
use windows::core::Result;

use super::controls::{self, IDCANCEL, IDOK};
use super::form::{At, Form, Part};
use super::spectrum::{self, Hsv};
use super::theme::colorref;
use super::{Frame, Which};
use crate::app;
use crate::win::screen;
use crate::win::window::{ClassSpec, Handler, point_of};

/// What was picked: the colour and, apart, its opacity (0..=1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picked {
    /// Opaque.
    pub rgb: Color,
    pub opacity: f64,
}

impl Picked {
    /// The colour with the opacity as its alpha.
    pub fn color(&self) -> Color {
        self.rgb
            .with_alpha((self.opacity.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

/// What to open the picker with.
pub struct Request {
    /// The colour shown first (its alpha is ignored; see `opacity`).
    pub rgb: Color,
    pub opacity: f64,
    /// A rectangle on screen (physical px) to open below, or above when there is no room.
    pub anchor: Option<PixelRect>,
    /// Disabled while the picker is open, and the window the picker stays above.
    pub owner: Option<HWND>,
    /// Add the picked colour to the custom swatches (the capture toolbar does).
    pub remember: bool,
}

/// Called once, after the picker has closed and outside any window handler: with the pick
/// on OK, `None` on Cancel or when the picker closes otherwise (also when its owner was
/// destroyed, so it must not assume the owner is still there).
pub type OnDone = Box<dyn FnOnce(Option<Picked>)>;

const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.ColorPicker");

// The custom-drawn area, in DIPs from the top-left of the content.
const SV_W: f64 = 200.0;
const SV_H: f64 = 150.0;
const GAP: f64 = 10.0;
const HUE_W: f64 = 18.0;
const PREVIEW_H: f64 = 28.0;
const SWATCH: f64 = 20.0;
const SWATCH_GAP: f64 = 4.0;
const PAD: f64 = 16.0;
const LABEL_W: f64 = 64.0;

/// Open the picker. If one is open already it is brought to the front and `on_done` hears
/// `None` at once.
pub fn open(request: Request, on_done: OnDone) {
    if super::activate_existing(Which::ColorPicker) {
        super::defer(move || on_done(None));
        return;
    }
    let handler = Rc::new(RefCell::new(Picker { ui: None }));
    let frame = Frame {
        class: &CLASS,
        title: &loc::t("cp.title"),
        resizable: false,
        topmost: true,
        tool: true,
        owner: request.owner,
    };
    let hwnd = match super::create_frame(&frame, handler.clone()) {
        Ok(h) => h,
        Err(e) => {
            app::log_error(&format!("opening the colour picker failed: {e}"));
            super::defer(move || on_done(None));
            return;
        }
    };
    let owner = request.owner;
    let ui = match Ui::build(hwnd, request, on_done) {
        Ok(ui) => ui,
        Err((e, on_done)) => {
            super::destroy(hwnd);
            app::log_error(&format!("opening the colour picker failed: {e}"));
            super::defer(move || on_done(None));
            return;
        }
    };
    let focus = ui.hex;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::ColorPicker, hwnd);
    super::show(hwnd, Some(focus));
    if let Some(owner) = owner {
        // SAFETY: disabling the owner as a modal dialog would; re-enabled in `finish`.
        unsafe {
            let _ = EnableWindow(owner, false);
        }
    }
}

struct Picker {
    ui: Option<Ui>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Square,
    Hue,
}

struct Ui {
    form: Form,
    hsv: Hsv,
    opacity: f64,
    initial: Picked,
    customs: Vec<Color>,
    anchor: Option<PixelRect>,
    owner: Option<HWND>,
    remember: bool,
    on_done: Option<OnDone>,
    drag: Option<Drag>,
    hex_label: HWND,
    hex: HWND,
    opacity_label: HWND,
    slider: HWND,
    readout: HWND,
    ok: HWND,
    cancel: HWND,
}

/// Where the custom-drawn parts are, in client pixels.
struct Regions {
    square: RECT,
    hue: RECT,
    preview: RECT,
    swatches: Vec<RECT>,
    bottom: i32,
}

impl Ui {
    fn build(
        hwnd: HWND,
        request: Request,
        on_done: OnDone,
    ) -> std::result::Result<Ui, (windows::core::Error, OnDone)> {
        match Self::controls(hwnd) {
            Ok((form, [hex_label, hex, opacity_label, slider, readout, ok, cancel])) => {
                let rgb = request.rgb.with_alpha(255);
                let opacity = request.opacity.clamp(0.0, 1.0);
                let mut ui = Ui {
                    form,
                    hsv: Hsv::from_rgb(rgb, 0.0),
                    opacity,
                    initial: Picked { rgb, opacity },
                    customs: custom_colors::read(&app::settings().custom_colors),
                    anchor: request.anchor,
                    owner: request.owner,
                    remember: request.remember,
                    on_done: Some(on_done),
                    drag: None,
                    hex_label,
                    hex,
                    opacity_label,
                    slider,
                    readout,
                    ok,
                    cancel,
                };
                controls::set_slider_pos(slider, (opacity * 100.0).round() as i32);
                ui.show_values(true);
                ui.fit(true);
                Ok(ui)
            }
            Err(e) => Err((e, on_done)),
        }
    }

    fn controls(hwnd: HWND) -> Result<(Form, [HWND; 7])> {
        let mut form = Form::new(hwnd, false)?;
        let hex_label = form.label(Part::Body, "Hex")?;
        let hex = form.edit(Part::Body, "")?;
        mono_font(&form, hex);
        let opacity_label = form.label(Part::Body, &loc::t("cp.opacity"))?;
        let slider = form.slider(Part::Body, 0, 100, 100)?;
        let readout = form.label(Part::Body, "100%")?;
        let ok = form.button(Part::Body, &loc::t("common.ok"), Some(IDOK))?;
        let cancel = form.button(Part::Body, &loc::t("common.cancel"), Some(IDCANCEL))?;
        Ok((
            form,
            [hex_label, hex, opacity_label, slider, readout, ok, cancel],
        ))
    }

    fn regions(&self) -> Regions {
        let f = &self.form;
        let (x, y) = (f.px(PAD), f.px(PAD));
        let square = rect(x, y, f.px(SV_W), f.px(SV_H));
        let hue = rect(square.right + f.px(GAP), y, f.px(HUE_W), f.px(SV_H));
        let preview = rect(x, square.bottom + f.px(GAP), hue.right - x, f.px(PREVIEW_H));
        let size = f.px(SWATCH);
        let top = preview.bottom + f.px(8.0);
        let swatches: Vec<RECT> = (0..self.customs.len())
            .map(|i| rect(x + i as i32 * (size + f.px(SWATCH_GAP)), top, size, size))
            .collect();
        let bottom = swatches.first().map_or(preview.bottom, |s| s.bottom) + f.px(GAP);
        Regions {
            square,
            hue,
            preview,
            swatches,
            bottom,
        }
    }

    /// Size and place the window: below the anchor, or above it, or centred.
    fn fit(&mut self, first: bool) {
        let regions = self.regions();
        let f = &self.form;
        let width = regions.hue.right + f.px(PAD);
        let items = [
            f.row_w(
                Some(self.hex_label),
                LABEL_W,
                vec![f.fixed(self.hex, 100.0)],
            ),
            f.row_w(
                Some(self.opacity_label),
                LABEL_W,
                vec![f.fill(self.slider), f.fixed(self.readout, 40.0)],
            ),
            f.buttons(&[], &[self.ok, self.cancel], 10.0),
        ];
        let top = [super::layout::Item::Space(regions.bottom - f.px(PAD))];
        let height = f.natural_height(&top, &items, &[], width);
        match (first, self.anchor, self.owner) {
            (true, Some(anchor), _) => self.place_near(anchor, width, height),
            (true, None, Some(owner)) => f.place(width, height, At::Over(owner)),
            (true, None, None) => f.place(width, height, At::Screen),
            (false, ..) => f.place(width, height, At::Here),
        }
        self.form.arrange(&top, &items, &[]);
    }

    /// C# `PositionNearAnchor`: below the anchor, above it when there is no room below,
    /// held inside the virtual screen.
    fn place_near(&self, anchor: PixelRect, width: i32, height: i32) {
        let (w, h) = self.form.window_size(width, height);
        let vs = screen::virtual_screen();
        let gap = self.form.px(8.0);
        let below = anchor.bottom() + gap;
        let above = anchor.y - gap - h;
        let y = if below + h <= vs.bottom() || above < vs.y {
            below
        } else {
            above
        };
        let x = anchor.x.clamp(vs.x, (vs.right() - w).max(vs.x));
        let y = y.clamp(vs.y, (vs.bottom() - h).max(vs.y));
        // SAFETY: moving our own window.
        unsafe {
            let _ = SetWindowPos(
                self.form.hwnd,
                None,
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn rgb(&self) -> Color {
        self.hsv.to_rgb()
    }

    /// Show the current values in the controls; the hex field only when the change did not
    /// come from it (rewriting it would move the caret).
    fn show_values(&mut self, hex: bool) {
        if hex {
            controls::set_text(self.hex, &spectrum::hex(self.rgb()));
        }
        controls::set_text(
            self.readout,
            &format!("{}%", (self.opacity * 100.0).round()),
        );
        self.repaint();
    }

    fn repaint(&self) {
        // SAFETY: invalidating our own window's drawn area (no erase: it is all painted).
        unsafe {
            let area = RECT {
                bottom: self.regions().bottom,
                ..self.client()
            };
            let _ = InvalidateRect(Some(self.form.hwnd), Some(&area), false);
        }
    }

    fn client(&self) -> RECT {
        let mut rc = RECT::default();
        // SAFETY: reading our own client rectangle.
        unsafe {
            let _ = GetClientRect(self.form.hwnd, &mut rc);
        }
        rc
    }

    // ------------------------------------------------------------------- input ---

    fn on_button_down(&mut self, (x, y): (i32, i32)) {
        let r = self.regions();
        if inside(&r.square, x, y) {
            self.drag = Some(Drag::Square);
        } else if inside(&r.hue, x, y) {
            self.drag = Some(Drag::Hue);
        } else if let Some(i) = r.swatches.iter().position(|s| inside(s, x, y)) {
            self.hsv = Hsv::from_rgb(self.customs[i], self.hsv.h);
            self.show_values(true);
            return;
        } else {
            return;
        }
        // SAFETY: capturing the mouse for our own window while dragging.
        unsafe {
            SetCapture(self.form.hwnd);
        }
        self.drag_to((x, y));
    }

    fn drag_to(&mut self, (x, y): (i32, i32)) {
        let r = self.regions();
        let fraction = |v: i32, lo: i32, hi: i32| {
            ((v - lo) as f64 / (hi - lo - 1).max(1) as f64).clamp(0.0, 1.0)
        };
        match self.drag {
            Some(Drag::Square) => {
                self.hsv.s = fraction(x, r.square.left, r.square.right);
                self.hsv.v = 1.0 - fraction(y, r.square.top, r.square.bottom);
            }
            Some(Drag::Hue) => {
                self.hsv.h = (fraction(y, r.hue.top, r.hue.bottom) * 360.0).min(359.999);
            }
            None => return,
        }
        self.show_values(true);
    }

    fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            // SAFETY: releasing our own capture.
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    /// Right-click on a custom swatch: forget it.
    fn on_right_click(&mut self, (x, y): (i32, i32)) {
        let r = self.regions();
        let Some(i) = r.swatches.iter().position(|s| inside(s, x, y)) else {
            return;
        };
        let gone = self.customs[i];
        self.customs = custom_colors::forget(&self.customs, gone);
        app::update_settings(|s| {
            let kept = custom_colors::forget(&custom_colors::read(&s.custom_colors), gone);
            s.custom_colors = custom_colors::to_settings(&kept);
        });
        self.fit(false);
        controls::invalidate(self.form.hwnd);
    }

    fn on_hex_changed(&mut self) {
        if let Some(c) = spectrum::parse_hex(&controls::text(self.hex)) {
            if c != self.rgb() {
                self.hsv = Hsv::from_rgb(c, self.hsv.h);
                self.show_values(false);
            }
        }
    }

    fn on_slider(&mut self) {
        self.opacity = controls::slider_pos(self.slider) as f64 / 100.0;
        self.show_values(false);
    }

    /// Report the result once, give the owner back its input, and close.
    fn finish(&mut self, hwnd: HWND, picked: Option<Picked>, destroy: bool) {
        self.end_drag();
        let Some(on_done) = self.on_done.take() else {
            return;
        };
        if let (Some(p), true) = (picked, self.remember) {
            app::update_settings(|s| {
                let list = custom_colors::remember(&custom_colors::read(&s.custom_colors), p.rgb);
                s.custom_colors = custom_colors::to_settings(&list);
            });
        }
        if let Some(owner) = self.owner {
            // SAFETY: re-enabling the owner before the picker goes, so it is activated next.
            unsafe {
                let _ = EnableWindow(owner, true);
            }
        }
        super::unregister(Which::ColorPicker, hwnd);
        if destroy {
            super::destroy(hwnd);
        }
        super::defer(move || on_done(picked));
    }

    // ------------------------------------------------------------------ paint ---

    fn paint(&self, hwnd: HWND) {
        let r = self.regions();
        let client = self.client();
        let (w, h) = (client.right, r.bottom.min(client.bottom));
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: painting our own window into a memory DC that is freed before EndPaint.
        unsafe {
            let hdc = BeginPaint(hwnd, &mut ps);
            let mem = CreateCompatibleDC(Some(hdc));
            let bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let area = rect(0, 0, w, h);
            FillRect(mem, &area, self.form.window_brush());
            self.draw(mem, &r);
            let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            let _ = EndPaint(hwnd, &ps);
        }
    }

    /// # Safety
    /// `hdc` must be a valid memory DC.
    unsafe fn draw(&self, hdc: HDC, r: &Regions) {
        let size = |rc: &RECT| ((rc.right - rc.left) as usize, (rc.bottom - rc.top) as usize);
        let (sw, sh) = size(&r.square);
        let (hw, hh) = size(&r.hue);
        let cell = self.form.px(4.0).max(1) as usize;
        // SAFETY: per the caller.
        unsafe {
            blit(hdc, &r.square, &spectrum::sv_pixels(self.hsv.h, sw, sh));
            blit(hdc, &r.hue, &spectrum::hue_pixels(hw, hh));
            // Before on the left, now on the right.
            let mid = (r.preview.left + r.preview.right) / 2;
            let before = RECT {
                right: mid,
                ..r.preview
            };
            let after = RECT {
                left: mid,
                ..r.preview
            };
            let current = Picked {
                rgb: self.rgb(),
                opacity: self.opacity,
            };
            for (rc, c) in [(before, self.initial.color()), (after, current.color())] {
                let (w, h) = size(&rc);
                blit(hdc, &rc, &spectrum::swatch_pixels(c, w, h, cell));
            }
            frame(hdc, &r.preview, Color::from_rgb(0x88, 0x88, 0x88));
            for (rc, &c) in r.swatches.iter().zip(&self.customs) {
                let (w, h) = size(rc);
                blit(hdc, rc, &spectrum::swatch_pixels(c, w, h, cell));
                let border = if c == current.rgb {
                    self.form.palette().accent
                } else {
                    Color::from_rgb(0x88, 0x88, 0x88)
                };
                frame(hdc, rc, border);
            }
            self.draw_markers(hdc, r);
        }
    }

    /// # Safety
    /// `hdc` must be a valid DC.
    unsafe fn draw_markers(&self, hdc: HDC, r: &Regions) {
        let f = &self.form;
        let x = r.square.left + (self.hsv.s * (r.square.right - r.square.left - 1) as f64) as i32;
        let y = r.square.top
            + ((1.0 - self.hsv.v) * (r.square.bottom - r.square.top - 1) as f64) as i32;
        let radius = f.px(5.0);
        let hue_y = r.hue.top + (self.hsv.h / 360.0 * (r.hue.bottom - r.hue.top - 1) as f64) as i32;
        let bar = rect(r.hue.left - 2, hue_y - 2, r.hue.right - r.hue.left + 4, 5);
        // SAFETY: per the caller; pens are created, selected, restored and deleted here.
        unsafe {
            let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            for (width, color, grow) in [(3, Color::BLACK, 1), (1, Color::WHITE, 0)] {
                let pen = CreatePen(PS_SOLID, width, colorref(color));
                let old = SelectObject(hdc, HGDIOBJ(pen.0));
                let rr = radius + grow;
                let _ = Ellipse(hdc, x - rr, y - rr, x + rr + 1, y + rr + 1);
                let _ = windows::Win32::Graphics::Gdi::Rectangle(
                    hdc,
                    bar.left - grow,
                    bar.top - grow,
                    bar.right + grow,
                    bar.bottom + grow,
                );
                SelectObject(hdc, old);
                let _ = DeleteObject(HGDIOBJ(pen.0));
            }
            SelectObject(hdc, old_brush);
        }
    }
}

/// The hex field reads best in a fixed-width font (C# Consolas).
fn mono_font(form: &Form, hex: HWND) {
    // SAFETY: giving our own edit box a font the form owns.
    unsafe {
        SendMessageW(
            hex,
            WM_SETFONT,
            Some(WPARAM(form.fonts.mono.0 as usize)),
            Some(LPARAM(1)),
        );
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Draw `pixels` (0x00RRGGBB, top-down) into `rc`.
///
/// # Safety
/// `hdc` must be a valid DC and `pixels` hold `rc`'s width times height.
pub(super) unsafe fn blit(hdc: HDC, rc: &RECT, pixels: &[u32]) {
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 || pixels.len() < (w * h) as usize {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: per the caller; the buffer matches the header.
    unsafe {
        SetDIBitsToDevice(
            hdc,
            rc.left,
            rc.top,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            pixels.as_ptr() as *const _,
            &info,
            DIB_RGB_COLORS,
        );
    }
}

/// # Safety
/// `hdc` must be a valid DC.
unsafe fn frame(hdc: HDC, rc: &RECT, color: Color) {
    // SAFETY: per the caller; the brush is deleted after use.
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        FrameRect(hdc, rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

impl Handler for Picker {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_PAINT => ui.paint(hwnd),
            WM_LBUTTONDOWN => ui.on_button_down(point_of(lparam)),
            WM_MOUSEMOVE => ui.drag_to(point_of(lparam)),
            WM_LBUTTONUP => ui.end_drag(),
            // The capture was taken away (another window, Alt+Tab): the drag is over.
            WM_CAPTURECHANGED => ui.drag = None,
            WM_RBUTTONUP => ui.on_right_click(point_of(lparam)),
            WM_HSCROLL if HWND(lparam.0 as _) == ui.slider => ui.on_slider(),
            WM_COMMAND => {
                let (id, code) = super::command_of(wparam);
                if id == IDOK {
                    let picked = Picked {
                        rgb: ui.rgb(),
                        opacity: ui.opacity,
                    };
                    ui.finish(hwnd, Some(picked), true);
                } else if id == IDCANCEL {
                    ui.finish(hwnd, None, true);
                } else if HWND(lparam.0 as _) == ui.hex && code == EN_CHANGE {
                    ui.on_hex_changed();
                }
            }
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                mono_font(&ui.form, ui.hex);
                ui.fit(false);
            }
            WM_CLOSE => ui.finish(hwnd, None, true),
            WM_DESTROY => ui.finish(hwnd, None, false),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
