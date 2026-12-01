//! The capture overlay (C# `CaptureOverlayWindow`): a topmost window over the whole virtual
//! desktop showing the frozen screenshot. The user frames an area (dragging, or clicking a
//! detected window or UI element), then annotates it and copies, saves, prints or pins it.
//!
//! Overlay-local coordinates are physical pixels with the virtual desktop's top-left at the
//! origin, so they index the screenshot directly. Annotations use them too: they stay glued
//! to the screenshot content while the region is moved or resized.
//!
//! The C# partials map to files here: `Selecting.cs` → selecting.rs, `Region.cs` →
//! region.rs, `Keyboard.cs` → keyboard.rs, `Tools.cs` → tools.rs, `History.cs` →
//! history.rs, `Output.cs` → output.rs, the toolbar → toolbar.rs and options.rs, the
//! annotations → editor/, `ElementDetector.cs` → detect.rs.

mod compose;
mod detect;
mod dialogs;
mod editor;
mod history;
mod keyboard;
mod loupe;
mod options;
mod output;
mod pointer;
mod region;
mod render;
mod selecting;
mod toolbar;
mod tools;
mod widgets;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use screenpaste_core::color::Color;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::geom::{PixelRect, Point, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::rendering::cursor_alpha::CursorSnapshot;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, HTCLIENT, KillTimer, SW_SHOW, SetForegroundWindow, SetTimer, ShowWindow,
    WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDBLCLK, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use self::editor::Editor;
use self::history::Live;
use self::keyboard::KeyState;
use self::loupe::Loupe;
use self::region::RegionDrag;
use self::selecting::{Detect, Framing};
use self::toolbar::Toolbar;
use crate::app::{self, CaptureMode};
use crate::gfx::annotations::AnnotationCache;
use crate::gfx::surface::Surface;
use crate::win::screen::{self, DetectedWindow};
use crate::win::window::{self, ClassSpec, CreateSpec, Handler, point_of};

/// The region's handles are this many px (at 100%) square, straddling its border.
const HANDLE_SIZE: f64 = 12.0;
/// The region is never resized smaller than this (C# `MinRegionSize`).
const MIN_REGION: f64 = 20.0;
/// How many custom colours the swatch rows keep (C# `MaxCustomColors`).
const MAX_CUSTOM_COLORS: usize = 8;

/// WM_TIMER ids.
const TIMER_SIZE_NOTE: usize = 1;
const TIMER_LOUPE_FLASH: usize = 2;
const TIMER_TOOLTIP: usize = 3;

const CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.Overlay")
};

/// Where the capture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Framing the area: hovering outlines a window or UI element, dragging frames a
    /// rectangle.
    Selecting,
    /// The area is chosen.
    Editing,
}

pub(crate) struct Overlay {
    hwnd: HWND,
    /// The virtual desktop in screen coordinates (the overlay covers exactly this).
    screen: PixelRect,
    /// The backdrop shown: this capture's screen, or a replayed snip (, / .).
    shot: Arc<BgraImage>,
    /// The pointer of the backdrop shown.
    shot_cursor: Option<CursorSnapshot>,
    /// This capture's own screen and pointer (F5 renews the screen).
    live: Live,
    windows: Vec<DetectedWindow>,
    mode: CaptureMode,
    phase: Phase,
    /// The chosen area (editing), overlay-local, whole pixels.
    selection: Rect,
    /// The pointer, overlay-local.
    cursor: Point,
    framing: Framing,
    detect: Detect,
    elements: Option<detect::ElementDetector>,
    surface: Option<Surface>,
    shot_bitmap: Option<(u64, ID2D1Bitmap)>,
    cursor_bitmap: Option<(u64, ID2D1Bitmap)>,
    editor: Editor,
    /// The tool defaults the capture started with; what changed is saved on close.
    start_defaults: ToolDefaults,
    custom_colors: Vec<Color>,
    start_custom_colors: Vec<Color>,
    toolbar: Option<Toolbar>,
    /// Space hid the toolbar.
    toolbar_hidden: bool,
    region_drag: Option<RegionDrag>,
    cache: AnnotationCache,
    /// What the blurs and magnifiers sample, kept until the next edit.
    sampled: Option<compose::Sampled>,
    keys: KeyState,
    /// Space went down mid-drag and is still down: the drag moves the area.
    space_held: bool,
    guide_lines: bool,
    show_cursor: bool,
    loupe: Loupe,
    /// A note after the size on the chip (a copied size, a new width ...), for a moment.
    size_note: Option<String>,
    closed: bool,
}

thread_local! {
    /// The running overlay, for the app's command handling (dialogs.rs).
    static CURRENT: RefCell<std::rc::Weak<RefCell<Overlay>>> =
        const { RefCell::new(std::rc::Weak::new()) };
}

/// Bring a running capture to the front.
pub fn activate(hwnd: HWND) {
    // SAFETY: activating our own window.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Forget the snip history and the last areas (the tray's "clear snip history").
pub fn clear_snip_history() {
    history::clear();
}

/// Capture the screen and open the overlay over it.
pub fn open(mode: CaptureMode, preset: Option<PixelRect>) -> Result<HWND, String> {
    // The pointer first: the overlay's own cursor would otherwise be the one captured.
    let pointer = crate::win::cursor::capture();
    let screen = screen::virtual_screen();
    let shot = Arc::new(screen::capture(screen).ok_or_else(|| "screen capture failed".to_owned())?);
    let windows: Vec<DetectedWindow> = screen::enumerate_windows(None);
    let elements = detect::ElementDetector::start(&windows);
    let local_windows = windows
        .into_iter()
        .map(|w| DetectedWindow {
            bounds: to_local_px(&w.bounds, &screen),
            ..w
        })
        .collect();
    let (cx, cy) = screen::cursor_pos();
    let settings = app::settings();
    let defaults = ToolDefaults::from_settings(&settings);
    let custom_colors: Vec<Color> = settings
        .custom_colors
        .iter()
        .filter_map(|hex| screenpaste_core::editor::color_text::parse(hex))
        .take(MAX_CUSTOM_COLORS)
        .collect();
    let overlay = Rc::new(RefCell::new(Overlay {
        hwnd: HWND::default(),
        screen,
        shot: shot.clone(),
        shot_cursor: pointer.clone(),
        live: Live {
            shot,
            cursor: pointer,
        },
        windows: local_windows,
        mode,
        phase: Phase::Selecting,
        selection: Rect::EMPTY,
        cursor: Point::new((cx - screen.x) as f64, (cy - screen.y) as f64),
        framing: Framing::default(),
        detect: Detect::default(),
        elements: Some(elements),
        surface: None,
        shot_bitmap: None,
        cursor_bitmap: None,
        editor: Editor::new(defaults.clone()),
        start_defaults: defaults,
        start_custom_colors: custom_colors.clone(),
        custom_colors,
        toolbar: None,
        toolbar_hidden: false,
        region_drag: None,
        cache: AnnotationCache::default(),
        sampled: None,
        keys: KeyState::new(&settings),
        space_held: false,
        guide_lines: settings.snip_guide_lines,
        show_cursor: settings.snip_show_cursor,
        loupe: Loupe::default(),
        size_note: None,
        closed: false,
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
    CURRENT.with(|c| *c.borrow_mut() = Rc::downgrade(&overlay));
    {
        let mut o = overlay.borrow_mut();
        o.hwnd = hwnd;
        o.surface = Some(Surface::new(hwnd));
        crate::win::ime::enable(hwnd, false);
        history::begin(&o.screen);
        match preset {
            Some(r) => {
                let local = history::fit_into(r.to_rect(), o.screen);
                o.accept_region(local);
            }
            None => o.update_detect(),
        }
    }
    if overlay.borrow().closed {
        // A snip mode with a preset area output it and left already.
        return Ok(hwnd);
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

/// A rectangle snapped to whole pixels.
fn snap(r: Rect) -> Rect {
    PixelRect::rounded(&r).to_rect()
}

/// Whether a mouse button is down right now.
fn button_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState has no preconditions.
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk.0 as i32) < 0 }
}

fn left_button_down() -> bool {
    button_down(VK_LBUTTON)
}

fn any_button_down() -> bool {
    button_down(VK_LBUTTON) || button_down(VK_RBUTTON) || button_down(VK_MBUTTON)
}

impl Overlay {
    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// The whole screenshot, overlay-local.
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

    /// The pointer now, overlay-local (the OS cursor, which key nudges move too).
    fn cursor_local(&self) -> Point {
        let (x, y) = screen::cursor_pos();
        Point::new((x - self.screen.x) as f64, (y - self.screen.y) as f64)
    }

    fn start_timer(&self, id: usize, ms: u32) {
        // SAFETY: a timer on our own window; killed when it fires or the window goes.
        unsafe {
            SetTimer(Some(self.hwnd), id, ms, None);
        }
    }

    fn stop_timer(&self, id: usize) {
        // SAFETY: killing our own timer (harmless when it is not running).
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    /// Leave the capture. However it closes, the tools' settings (and custom colours) this
    /// capture changed are saved, so the next one starts from here.
    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.editor.commit_text();
        self.persist_settings();
        if let Some(e) = &self.elements {
            e.cancel();
        }
        // Destroying the window from inside its own handler never reaches our WM_DESTROY
        // (the handler is busy), so the app hears it here.
        app::post(app::AppCommand::CaptureClosed);
        // SAFETY: destroying our own window.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    /// Save what this capture changed, and only that, so it never puts back defaults the
    /// Settings window set meanwhile (C# `PersistSettings`).
    fn persist_settings(&self) {
        let now = self.editor.defaults.clone();
        if now == self.start_defaults && self.custom_colors == self.start_custom_colors {
            return;
        }
        let start = self.start_defaults.clone();
        let colors_changed = self.custom_colors != self.start_custom_colors;
        let (start_colors, now_colors) =
            (self.start_custom_colors.clone(), self.custom_colors.clone());
        app::update_settings(move |s| {
            let current = ToolDefaults::from_settings(s);
            ToolDefaults::merge(&start, &now, &current).write_to(s);
            if colors_changed {
                // Merge, not overwrite: a recording editor or the colour picker may have
                // changed the swatches while this capture was open.
                use screenpaste_core::editor::custom_colors;
                let current = custom_colors::read(&s.custom_colors);
                let merged = custom_colors::merge(&start_colors, &now_colors, &current);
                s.custom_colors = custom_colors::to_settings(&merged);
            }
        });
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

    fn on_timer(&mut self, id: usize) {
        self.stop_timer(id);
        match id {
            TIMER_SIZE_NOTE => self.size_note = None,
            TIMER_LOUPE_FLASH => self.loupe.picked = false,
            TIMER_TOOLTIP => {
                if let Some(t) = &mut self.toolbar {
                    t.show_tooltip();
                }
            }
            _ => return,
        }
        self.invalidate();
    }

    /// Show `note` after the size on the chip for a moment (a copied size, a new width ...).
    fn flash_size_note(&mut self, note: String) {
        self.size_note = Some(note);
        self.start_timer(TIMER_SIZE_NOTE, 1200);
        self.invalidate();
    }

    /// The window lost the activation: a modifier tap or a held key ends there.
    fn on_deactivated(&mut self) {
        self.keys.taps.cancel();
        self.space_held = false;
        self.editor.commit_nudge();
    }

    /// The mouse capture went elsewhere mid-drag (Alt+Tab, another window taking it): the
    /// drag is over.
    fn on_capture_lost(&mut self) {
        self.framing.pressed = false;
        self.framing.dragging = false;
        self.space_held = false;
        self.region_drag = None;
        if self.editor.drag.is_some() {
            let p = self.cursor;
            self.editor.release(p, false);
        }
        if let Some(t) = &mut self.toolbar {
            t.end_drag();
        }
    }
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
            WM_LBUTTONDOWN => self.on_left_down(local(), false),
            WM_LBUTTONDBLCLK => self.on_left_down(local(), true),
            WM_LBUTTONUP => self.on_left_up(local()),
            WM_RBUTTONDOWN => self.keys.taps.cancel(),
            WM_RBUTTONUP => self.on_right_up(local()),
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => self.on_middle_down(local()),
            WM_MOUSEWHEEL => self.on_wheel((wparam.0 >> 16) as u16 as i16 as i32),
            WM_CAPTURECHANGED => self.on_capture_lost(),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.on_key_down(wparam.0 as u32, lparam) && msg == WM_SYSKEYDOWN {
                    return None; // Alt+F4 and the like
                }
            }
            WM_KEYUP | WM_SYSKEYUP => self.on_key_up(wparam.0 as u32),
            WM_CHAR | WM_SYSCHAR => self.on_char_unit(wparam.0 as u16),
            WM_IME_STARTCOMPOSITION => {
                self.place_ime_window();
                return None;
            }
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => self.on_deactivated(),
            WM_TIMER => self.on_timer(wparam.0),
            // The overlay always covers the whole desktop: ignore the suggested rect.
            WM_DPICHANGED => return Some(LRESULT(0)),
            // A resolution or monitor change invalidates the frozen screenshot while framing.
            WM_DISPLAYCHANGE => {
                if self.phase == Phase::Selecting {
                    self.close();
                }
            }
            WM_CLOSE => self.close(),
            WM_DESTROY => {
                if !self.closed {
                    // Destroyed from outside (the app exiting).
                    self.closed = true;
                    if let Some(e) = &self.elements {
                        e.cancel();
                    }
                    app::post(app::AppCommand::CaptureClosed);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
