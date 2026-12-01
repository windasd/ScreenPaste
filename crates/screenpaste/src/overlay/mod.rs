//! The capture overlay (C# `CaptureOverlayWindow`): a topmost window over the whole
//! virtual desktop showing the frozen screenshot. The user frames an area (dragging, or
//! clicking a detected window), then annotates it and copies, saves or pins it.
//!
//! Overlay-local coordinates are physical pixels with the virtual desktop's top-left at the
//! origin, so they index the screenshot directly. Annotations use them too: they stay glued
//! to the screenshot content while the region is moved or resized.

mod editor;
mod output;
mod render;
mod toolbar;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::axis_lock;
use screenpaste_core::editor::handle_geometry;
use screenpaste_core::editor::output_action::OutputAction;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, HTCLIENT, IDC_ARROW, IDC_CROSS, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW,
    IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW, SW_SHOW, SetCursor, SetForegroundWindow,
    ShowWindow, WM_CHAR, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use self::editor::Editor;
use self::toolbar::{Toolbar, ToolbarAction, ToolbarState};
use crate::app::{self, AppCommand, CaptureMode};
use crate::gfx::annotations::AnnotationCache;
use crate::gfx::surface::Surface;
use crate::win::screen::{self, DetectedWindow};
use crate::win::tray::BalloonIcon;
use crate::win::window::{self, ClassSpec, CreateSpec, Handler, point_of};
use crate::win::{self as platform, clipboard};

/// A press that moves less than this is a click (picks the detected window).
const CLICK_SLOP: f64 = 3.0;
/// Handles of the region are this many px (at 100%) square, straddling its border.
const HANDLE_SIZE: f64 = 8.0;
/// The region is never resized smaller than this.
const MIN_REGION: f64 = 1.0;

const CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.Overlay")
};

/// Where the capture is.
enum Phase {
    /// Framing the area: hovering outlines a window, dragging frames a rectangle.
    Selecting {
        drag_start: Option<Point>,
        hover: Option<Rect>,
    },
    /// The area is chosen.
    Editing { selection: Rect },
}

/// Adjusting the chosen region while editing (C# `CaptureOverlayWindow.Region.cs`).
enum RegionDrag {
    Move {
        start: Rect,
        grab: Point,
    },
    Resize {
        handle: usize,
        start: Rect,
        grab: Point,
    },
}

pub(crate) struct Overlay {
    hwnd: HWND,
    /// The virtual desktop in screen coordinates (the overlay covers exactly this).
    screen: PixelRect,
    shot: Arc<BgraImage>,
    windows: Vec<DetectedWindow>,
    mode: CaptureMode,
    phase: Phase,
    cursor: Point,
    surface: Option<Surface>,
    shot_bitmap: Option<(u64, ID2D1Bitmap)>,
    editor: Editor,
    /// The tool defaults the capture started with; changed ones are saved on close.
    start_defaults: ToolDefaults,
    toolbar: Option<Toolbar>,
    region_drag: Option<RegionDrag>,
    cache: AnnotationCache,
}

/// Bring a running capture to the front.
pub fn activate(hwnd: HWND) {
    // SAFETY: activating our own window.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Capture the screen and open the overlay over it.
pub fn open(mode: CaptureMode, preset: Option<PixelRect>) -> Result<HWND, String> {
    let screen = screen::virtual_screen();
    let shot = screen::capture(screen).ok_or_else(|| "screen capture failed".to_owned())?;
    let windows = screen::enumerate_windows(None)
        .into_iter()
        .map(|w| DetectedWindow {
            bounds: to_local_px(&w.bounds, &screen),
            ..w
        })
        .collect();
    let (cx, cy) = screen::cursor_pos();
    let defaults = ToolDefaults::from_settings(&app::settings());
    let overlay = Rc::new(RefCell::new(Overlay {
        hwnd: HWND::default(),
        screen,
        shot: Arc::new(shot),
        windows,
        mode,
        phase: Phase::Selecting {
            drag_start: None,
            hover: None,
        },
        cursor: Point::new((cx - screen.x) as f64, (cy - screen.y) as f64),
        surface: None,
        shot_bitmap: None,
        editor: Editor::new(defaults.clone()),
        start_defaults: defaults,
        toolbar: None,
        region_drag: None,
        cache: AnnotationCache::default(),
    }));
    let hwnd = window::create(
        &CreateSpec {
            class: &CLASS,
            title: "ScreenPaste",
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            style: WS_POPUP,
            bounds: screen,
            owner: None,
        },
        overlay.clone(),
    )
    .map_err(|e| e.message())?;
    {
        let mut o = overlay.borrow_mut();
        o.hwnd = hwnd;
        o.surface = Some(Surface::new(hwnd));
        match preset {
            Some(r) => {
                let local = clip_to(&to_local_px(&r, &screen).to_rect(), &screen);
                o.choose(local);
            }
            None => o.update_hover(),
        }
    }
    // SAFETY: showing and focusing our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(hwnd)
}

/// A screen rectangle moved into overlay-local pixels.
fn to_local_px(r: &PixelRect, screen: &PixelRect) -> PixelRect {
    PixelRect::new(r.x - screen.x, r.y - screen.y, r.width, r.height)
}

/// `r` clipped to the overlay.
fn clip_to(r: &Rect, screen: &PixelRect) -> Rect {
    let full = Rect::new(0.0, 0.0, screen.width as f64, screen.height as f64);
    let c = r.intersect(&full);
    if c.is_empty() { full } else { c }
}

/// The handle of `region` under `p`, if any.
fn handle_at(region: Rect, p: Point, size: f64) -> Option<usize> {
    let tops = handle_geometry::place(region, size, false);
    tops.iter().position(|t| {
        Rect::new(t.x, t.y, size, size)
            .inflate(2.0, 2.0)
            .contains(p)
    })
}

fn load_cursor(id: PCWSTR) {
    // SAFETY: loading and setting a system cursor.
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

impl Overlay {
    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn bounds(&self) -> Rect {
        Rect::new(
            0.0,
            0.0,
            self.screen.width as f64,
            self.screen.height as f64,
        )
    }

    /// The scale (1.0 = 96 dpi) of the monitor at an overlay point, for sizing the chrome.
    fn scale_at(&self, p: Point) -> f64 {
        screen::monitor_at(p.x as i32 + self.screen.x, p.y as i32 + self.screen.y).scale
    }

    fn handle_size(&self, region: Rect) -> f64 {
        (HANDLE_SIZE * self.scale_at(region.center())).round()
    }

    fn close(&mut self) {
        self.editor.commit_text();
        if self.editor.defaults != self.start_defaults {
            let d = self.editor.defaults.clone();
            app::update_settings(|s| d.write_to(s));
        }
        // SAFETY: destroying our own window; WM_DESTROY tells the app.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    /// The window under the cursor while framing.
    fn update_hover(&mut self) {
        let (x, y) = (self.cursor.x as i32, self.cursor.y as i32);
        let hover = screen::window_at(&self.windows, x, y)
            .map(|w| clip_to(&w.bounds.to_rect(), &self.screen))
            .or_else(|| {
                // No window: the monitor under the cursor.
                let m = screen::monitor_at(x + self.screen.x, y + self.screen.y);
                Some(clip_to(
                    &to_local_px(&m.bounds, &self.screen).to_rect(),
                    &self.screen,
                ))
            });
        if let Phase::Selecting {
            hover: h,
            drag_start: None,
        } = &mut self.phase
        {
            *h = hover;
        }
    }

    /// The area currently lit: the selection, the rectangle being dragged, or the window
    /// under the cursor.
    fn lit_rect(&self) -> Option<Rect> {
        match &self.phase {
            Phase::Editing { selection } => Some(*selection),
            Phase::Selecting {
                drag_start: Some(start),
                ..
            } => Some(Rect::from_points(*start, self.cursor)),
            Phase::Selecting { hover, .. } => *hover,
        }
    }

    fn selection(&self) -> Option<Rect> {
        match self.phase {
            Phase::Editing { selection } => Some(selection),
            Phase::Selecting { .. } => None,
        }
    }

    fn set_selection(&mut self, r: Rect) {
        self.phase = Phase::Editing { selection: r };
        self.relayout_toolbar();
    }

    fn relayout_toolbar(&mut self) {
        let Some(sel) = self.selection() else {
            self.toolbar = None;
            return;
        };
        let m = screen::monitor_at(
            sel.center().x as i32 + self.screen.x,
            sel.center().y as i32 + self.screen.y,
        );
        let monitor = to_local_px(&m.bounds, &self.screen).to_rect();
        self.toolbar = Some(Toolbar::layout(
            sel,
            monitor,
            m.scale,
            self.editor.tool_color(),
        ));
    }

    /// The area is framed: act on it as the capture mode says.
    fn choose(&mut self, selection: Rect) {
        self.set_selection(selection);
        match self.mode {
            CaptureMode::Copy | CaptureMode::LastAreaCopy | CaptureMode::FullScreenCopy => {
                self.output(OutputAction::Copy)
            }
            CaptureMode::Pin => self.output(OutputAction::Pin),
            CaptureMode::CopyAndPin => self.output(OutputAction::CopyAndPin),
            CaptureMode::Normal | CaptureMode::ActiveWindow | CaptureMode::ActiveScreen => {}
        }
    }

    fn back_to_selecting(&mut self) {
        self.editor.commit_text();
        self.phase = Phase::Selecting {
            drag_start: None,
            hover: None,
        };
        self.toolbar = None;
        self.update_hover();
        self.invalidate();
    }

    // ------------------------------------------------------------- output ---

    /// The framed pixels with the annotations drawn in.
    fn result_image(&mut self) -> Option<BgraImage> {
        self.editor.commit_text();
        let sel = self.selection()?;
        match output::compose(&self.shot, sel, &self.editor.annotations) {
            Ok(img) => Some(img),
            Err(e) => {
                app::log_error(&format!("composing the capture failed: {}", e.message()));
                self.shot.crop(PixelRect::rounded(&sel))
            }
        }
    }

    /// Copy, save or pin the result, then close.
    fn output(&mut self, action: OutputAction) {
        let Some(sel) = self.selection() else { return };
        let Some(img) = self.result_image() else {
            return;
        };
        let at = (
            sel.x.round() as i32 + self.screen.x,
            sel.y.round() as i32 + self.screen.y,
        );
        let screen_rect = PixelRect::new(at.0, at.1, img.width() as i32, img.height() as i32);
        let copy = |img: &BgraImage, hwnd| {
            clipboard::set_image(Some(hwnd), img);
        };
        match action {
            OutputAction::None => return,
            OutputAction::Copy => copy(&img, self.hwnd),
            OutputAction::Pin => app::post(AppCommand::Pin {
                image: Arc::new(img),
                at,
            }),
            OutputAction::CopyAndPin => {
                copy(&img, self.hwnd);
                app::post(AppCommand::Pin {
                    image: Arc::new(img),
                    at,
                });
            }
            OutputAction::Save | OutputAction::QuickSave => save_png(&img),
        }
        app::post(AppCommand::AreaSnipped(screen_rect));
        self.close();
    }

    // ------------------------------------------------------------- pointer ---

    fn on_mouse_move(&mut self, p: Point) {
        self.cursor = p;
        let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
        let ctrl = platform::modifiers().contains(ModifierKeys::CONTROL);
        match &self.phase {
            Phase::Selecting {
                drag_start: None, ..
            } => self.update_hover(),
            Phase::Selecting { .. } => {}
            Phase::Editing { .. } => {
                if let Some(drag) = &self.region_drag {
                    let bounds = self.bounds();
                    let r = match *drag {
                        RegionDrag::Move { start, grab } => {
                            let (dx, dy) = if shift {
                                axis_lock::apply(p.x - grab.x, p.y - grab.y)
                            } else {
                                (p.x - grab.x, p.y - grab.y)
                            };
                            handle_geometry::clamp_into(start.offset(dx, dy), bounds, MIN_REGION)
                        }
                        RegionDrag::Resize {
                            handle,
                            start,
                            grab,
                        } => {
                            let (dx, dy) = (p.x - grab.x, p.y - grab.y);
                            if ctrl {
                                handle_geometry::drag_edges_symmetric(
                                    start, handle, dx, dy, MIN_REGION, bounds,
                                )
                            } else {
                                handle_geometry::drag_edges(
                                    start, handle, dx, dy, MIN_REGION, bounds,
                                )
                            }
                        }
                    };
                    self.set_selection(r);
                } else if self.editor.drag.is_some() {
                    self.editor.drag_to(p, shift);
                } else if let Some(t) = &mut self.toolbar {
                    t.set_hover(p);
                }
            }
        }
        self.invalidate();
    }

    fn on_left_down(&mut self, p: Point) {
        self.cursor = p;
        // SAFETY: capturing the mouse for our own window; released on button up.
        unsafe {
            SetCapture(self.hwnd);
        }
        let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
        match self.phase {
            Phase::Selecting {
                ref mut drag_start, ..
            } => *drag_start = Some(p),
            Phase::Editing { selection } => {
                if let Some(action) = self
                    .toolbar
                    .as_ref()
                    .and_then(|t| t.contains(p).then(|| t.hit(p)).flatten())
                {
                    self.on_toolbar(action);
                } else if self.toolbar.as_ref().is_some_and(|t| t.contains(p)) {
                    // the toolbar's own background: nothing
                } else if let Some(handle) = handle_at(selection, p, self.handle_size(selection)) {
                    self.editor.commit_text();
                    self.region_drag = Some(RegionDrag::Resize {
                        handle,
                        start: selection,
                        grab: p,
                    });
                } else if selection.contains(p) {
                    let on_annotation = self.editor.annotation_at(p).is_some();
                    if self.editor.tool == ToolKind::None && !on_annotation {
                        self.editor.commit_text();
                        self.editor.selected = None;
                        self.region_drag = Some(RegionDrag::Move {
                            start: selection,
                            grab: p,
                        });
                    } else {
                        self.editor.press(p, shift);
                    }
                }
            }
        }
        self.invalidate();
    }

    fn on_left_up(&mut self, p: Point) {
        self.cursor = p;
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
        match &self.phase {
            Phase::Selecting {
                drag_start: Some(start),
                hover,
            } => {
                let dragged = (p - *start).length() >= CLICK_SLOP;
                let chosen = if dragged {
                    Some(clip_to(&Rect::from_points(*start, p), &self.screen))
                } else {
                    *hover
                };
                match chosen.filter(|r| r.width >= 1.0 && r.height >= 1.0) {
                    Some(selection) => self.choose(selection),
                    None => {
                        self.phase = Phase::Selecting {
                            drag_start: None,
                            hover: None,
                        }
                    }
                }
            }
            Phase::Selecting { .. } => {}
            Phase::Editing { selection } => {
                let selection = *selection;
                if self.region_drag.take().is_some() {
                    self.relayout_toolbar();
                } else if self.editor.drag.is_some() {
                    self.editor.release(p, shift);
                    if self.editor.tool == ToolKind::Magnify {
                        self.editor.place_new_magnifier(selection);
                    }
                    self.editor.history.seal();
                }
            }
        }
        self.invalidate();
    }

    fn on_double_click(&mut self, p: Point) {
        match self.phase {
            Phase::Editing { selection }
                if selection.contains(p) && self.editor.tool == ToolKind::None =>
            {
                let action =
                    OutputAction::parse(&app::settings().double_click_action, OutputAction::Copy);
                self.output(action);
            }
            Phase::Editing { .. } => self.on_left_down(p),
            Phase::Selecting { .. } => self.on_left_down(p),
        }
    }

    /// A right-click undoes the innermost thing in progress: the text, the selected
    /// annotation, the tool, and finally the region (C# `RightClickPolicy`, simplified until
    /// the ported policy is wired in).
    fn on_right_up(&mut self) {
        match self.phase {
            Phase::Selecting {
                drag_start: Some(_),
                ..
            } => {
                self.phase = Phase::Selecting {
                    drag_start: None,
                    hover: None,
                };
                self.update_hover();
            }
            Phase::Selecting { .. } => {
                self.close();
                return;
            }
            Phase::Editing { .. } => {
                if self.editor.text.is_some() {
                    self.editor.commit_text();
                } else if self.editor.selected.is_some() {
                    self.editor.selected = None;
                } else if self.editor.tool != ToolKind::None {
                    self.editor.select_tool(self.editor.tool);
                    self.relayout_toolbar();
                } else {
                    self.back_to_selecting();
                }
            }
        }
        self.invalidate();
    }

    fn on_toolbar(&mut self, action: ToolbarAction) {
        match action {
            ToolbarAction::Tool(tool) => {
                self.editor.select_tool(tool);
                self.relayout_toolbar();
            }
            ToolbarAction::Undo => self.editor.undo(),
            ToolbarAction::Redo => self.editor.redo(),
            ToolbarAction::Copy => self.output(OutputAction::Copy),
            ToolbarAction::Save => self.output(OutputAction::QuickSave),
            ToolbarAction::Pin => self.output(OutputAction::Pin),
            ToolbarAction::Close => self.close(),
            ToolbarAction::Color(c) => self.editor.set_tool_color(c),
        }
    }

    // ------------------------------------------------------------ keyboard ---

    fn on_key(&mut self, key: Key, modifiers: ModifierKeys) {
        let ctrl = modifiers == ModifierKeys::CONTROL;
        let ctrl_shift = modifiers == ModifierKeys::CONTROL | ModifierKeys::SHIFT;
        let editing = matches!(self.phase, Phase::Editing { .. });
        if editing && self.editor.text.is_some() {
            match key {
                Key::Escape => self.editor.commit_text(),
                Key::Return if ctrl => self.editor.commit_text(),
                _ => {}
            }
            self.invalidate();
            return;
        }
        match key {
            Key::Escape => self.close(),
            Key::Return if editing => {
                let action = OutputAction::parse(&app::settings().enter_action, OutputAction::Copy);
                self.output(action);
            }
            Key::C if editing && ctrl => self.output(OutputAction::Copy),
            Key::T if editing && ctrl => self.output(OutputAction::Pin),
            Key::S if editing && (ctrl || ctrl_shift) => self.output(OutputAction::QuickSave),
            Key::Z if editing && ctrl => self.editor.undo(),
            Key::Y if editing && ctrl => self.editor.redo(),
            Key::Z if editing && ctrl_shift => self.editor.clear_all(),
            Key::Delete if editing => {
                self.editor.delete_selected();
            }
            _ => {}
        }
        self.invalidate();
    }

    fn on_char(&mut self, c: char) {
        if self.editor.text.is_some() {
            self.editor.type_char(c);
            self.invalidate();
        }
    }

    /// The cursor for where the pointer is.
    fn set_cursor(&self) {
        let p = self.cursor;
        let Phase::Editing { selection } = self.phase else {
            load_cursor(IDC_CROSS);
            return;
        };
        if self.toolbar.as_ref().is_some_and(|t| t.contains(p)) {
            load_cursor(IDC_ARROW);
            return;
        }
        let handle = match &self.region_drag {
            Some(RegionDrag::Resize { handle, .. }) => Some(*handle),
            Some(RegionDrag::Move { .. }) => {
                load_cursor(IDC_SIZEALL);
                return;
            }
            None => handle_at(selection, p, self.handle_size(selection)),
        };
        let id = match handle {
            Some(handle_geometry::NW | handle_geometry::SE) => IDC_SIZENWSE,
            Some(handle_geometry::NE | handle_geometry::SW) => IDC_SIZENESW,
            Some(handle_geometry::N | handle_geometry::S) => IDC_SIZENS,
            Some(_) => IDC_SIZEWE,
            None if selection.contains(p) && self.editor.annotation_at(p).is_some() => IDC_SIZEALL,
            None if selection.contains(p) && self.editor.tool == ToolKind::Text => IDC_IBEAM,
            None if selection.contains(p) && self.editor.tool == ToolKind::None => IDC_SIZEALL,
            None => IDC_CROSS,
        };
        load_cursor(id);
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        if let Some(mut surface) = self.surface.take() {
            surface.draw(Color::BLACK, |painter, generation| {
                render::frame(self, painter, generation)
            });
            self.surface = Some(surface);
        }
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    /// What the toolbar shows right now.
    fn toolbar_state(&self) -> ToolbarState {
        ToolbarState {
            tool: self.editor.tool,
            can_undo: self.editor.history.can_undo(),
            can_redo: self.editor.history.can_redo(),
            color: self.editor.tool_color(),
            next_number: self.editor.numbers.next(),
        }
    }
}

/// Quick save: a time-stamped PNG in the save folder, reported in a balloon.
fn save_png(img: &BgraImage) {
    let dir = std::path::PathBuf::from(app::settings().save_directory);
    let path = dir.join(format!("ScreenPaste_{}.png", app::file_stamp()));
    let saved = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|_| crate::gfx::encode_png(img).map_err(|e| e.message()))
        .and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
    let (text, icon) = match saved {
        Ok(()) => (loc::tf("rec.saved", &[&path.display()]), BalloonIcon::Info),
        Err(e) => (e, BalloonIcon::Error),
    };
    app::post(AppCommand::Balloon { text, icon });
}

impl Handler for Overlay {
    fn handle(&mut self, _hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let local = || {
            let (x, y) = point_of(lparam);
            Point::new(x as f64, y as f64)
        };
        match msg {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SIZE => {
                if let Some(s) = &mut self.surface {
                    s.resize();
                }
            }
            WM_SETCURSOR if (lparam.0 as u32 & 0xFFFF) == HTCLIENT => {
                self.set_cursor();
                return Some(LRESULT(1));
            }
            WM_MOUSEMOVE => self.on_mouse_move(local()),
            WM_LBUTTONDOWN => self.on_left_down(local()),
            WM_LBUTTONUP => self.on_left_up(local()),
            WM_LBUTTONDBLCLK => self.on_double_click(local()),
            WM_RBUTTONUP => self.on_right_up(),
            WM_MBUTTONUP => {
                if let Phase::Editing { selection } = self.phase {
                    if selection.contains(local()) {
                        let action = OutputAction::parse(
                            &app::settings().middle_click_action,
                            OutputAction::Pin,
                        );
                        self.output(action);
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.on_key(Key::from_vk(wparam.0 as u32), platform::modifiers())
            }
            // Shift changes square / straight / 45° while dragging.
            WM_KEYUP => self.on_mouse_move(self.cursor),
            WM_CHAR => {
                if let Some(c) = char::from_u32(wparam.0 as u32) {
                    self.on_char(c);
                }
            }
            // The overlay always covers the whole desktop: ignore the suggested rect.
            WM_DPICHANGED => return Some(LRESULT(0)),
            WM_DESTROY => app::post(AppCommand::CaptureClosed),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
