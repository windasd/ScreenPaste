//! The post-recording editor (C# `RecordingEditorWindow`): previews the intermediate clip,
//! trims it with two handles on a timeline, annotates it (text, shapes, lines, stickers,
//! Gaussian and mosaic regions, static across the clip), and exports the kept span to GIF,
//! MP4 or WebP through ffmpeg with determinate progress. The intermediate is deleted when
//! the window closes, saved or not; a save is reported with `rec.saved`.
//!
//! The window is plain Win32 drawn with Direct2D, except the font list (a standard combo
//! box). ffmpeg never runs on the UI thread: a decoder thread ([`preview`]) and an export
//! worker ([`export_job`]) post `WM_APP_PREVIEW` / `WM_APP_EXPORT` to the window when they
//! have something. Dialogs are modal loops, so the window hands them to the app as
//! [`EditorRequest`]s (`RecordingCommand::Editor`), which runs them from its command
//! handling and calls back into the editor ([`run_request`]).

mod annotate;
mod dialogs;
mod export_job;
mod font_combo;
mod input;
mod layout;
mod preview;
mod render;
mod timeline;
mod widgets;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use screenpaste_core::color::Color;
use screenpaste_core::editor::tool_defaults::ToolDefaults;
use screenpaste_core::geom::{Matrix, PixelRect, Point, Size};
use screenpaste_core::image::BgraImage;
use screenpaste_core::input::key_chord::KeyChord;
use screenpaste_core::recording::editor::{parse_custom_colors, preview_box, with_custom_color};
use screenpaste_core::recording::format::RecordingFormat;
use screenpaste_core::recording::preview::FrameSize;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, SW_SHOW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WS_CAPTION, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

use super::RecordingCommand;
use super::export::ExportError;
use crate::app::{self, AppCommand};
use crate::gfx::annotations::AnnotationCache;
use crate::gfx::surface::Surface;
use crate::win::window::{self, ClassSpec, CreateSpec};
use crate::win::{self as platform, clipboard, screen};
use annotate::Annotator;
use export_job::{ExportJob, ExportSpec};
use font_combo::FontCombo;
use layout::{Geometry, PALETTE, Widget};
use preview::Player;
use render::BlurTiles;
use timeline::Transport;
use widgets::Theme;

/// Posted by the decoder thread: the clip's length or a frame waits in the player's inbox.
const WM_APP_PREVIEW: u32 = WM_APP + 1;
/// Posted by the export worker: new progress, or the outcome.
const WM_APP_EXPORT: u32 = WM_APP + 2;
/// Posted to an editor whose request found it busy: hand the request back to the app.
const WM_APP_RETRY: u32 = WM_APP + 3;
/// How often, and how many times, the intermediate's deletion is retried while ffmpeg lets
/// go of it.
const DELETE_RETRY: Duration = Duration::from_millis(100);
const DELETE_ATTEMPTS: u32 = 30;

const CLASS: ClassSpec = ClassSpec {
    arrow_cursor: false,
    ..ClassSpec::new("ScreenPaste.RecordingEditor")
};

/// The finished intermediate recording the editor works on.
#[derive(Debug, Clone)]
pub(super) struct EditorClip {
    pub path: PathBuf,
    pub ffmpeg: PathBuf,
    pub fps: u32,
    /// The clip's size in px (the recorded region, even-sized).
    pub width: u32,
    pub height: u32,
}

/// Modal work the editor hands to the app: dialogs never run inside a window handler.
pub enum EditorRequest {
    /// Ask where to save, then export there (`copy`: and put the file on the clipboard).
    SavePath { copy: bool },
    /// Ask for a sticker image.
    ChooseSticker,
    /// Ask for a colour for the current tool.
    PickColor,
    /// Ask whether to discard the recording, then close.
    ConfirmClose,
    /// Tell the user something went wrong.
    ShowError(String),
}

thread_local! {
    /// The open editors, by window handle.
    static EDITORS: RefCell<Vec<(isize, Rc<RefCell<Editor>>)>> = const { RefCell::new(Vec::new()) };
    /// Threads deleting closed editors' intermediates, joined when the app exits.
    static CLEANUPS: RefCell<Vec<JoinHandle<()>>> = const { RefCell::new(Vec::new()) };
    /// Requests that found their editor busy, by window, waiting for `WM_APP_RETRY`.
    static DEFERRED: RefCell<Vec<(isize, EditorRequest)>> = const { RefCell::new(Vec::new()) };
}

/// The requests deferred for `window`, taken out of the waiting list.
fn take_deferred(window: isize) -> Vec<EditorRequest> {
    DEFERRED.with(|d| {
        let mut d = d.borrow_mut();
        let (mine, rest): (Vec<_>, Vec<_>) = d.drain(..).partition(|(w, _)| *w == window);
        *d = rest;
        mine.into_iter().map(|(_, request)| request).collect()
    })
}

/// The undo / redo / copy keys (the user's editor hotkeys).
struct Gestures {
    undo: Option<KeyChord>,
    redo: Option<KeyChord>,
    copy: Option<KeyChord>,
    undo_text: String,
    redo_text: String,
}

/// What the left button is holding.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    /// A button, clicked when released over it.
    Widget(usize),
    /// A slider being dragged.
    Slider(layout::SliderId, screenpaste_core::geom::Rect),
    Timeline,
    Video,
}

struct Editor {
    hwnd: HWND,
    clip: EditorClip,
    theme: Theme,
    geometry: Geometry,
    widgets: Vec<Widget>,
    surface: Option<Surface>,
    cache: AnnotationCache,
    /// The newest decoded frame (the preview's size) and a counter bumped with each one.
    frame: Option<BgraImage>,
    frame_serial: u64,
    /// The frame on the render target: its generation and serial.
    frame_bitmap: Option<(u64, u64, ID2D1Bitmap)>,
    blur_tiles: BlurTiles,
    transport: Transport,
    annot: Annotator,
    /// The tools' look, shared with the capture toolbar's settings.
    defaults: ToolDefaults,
    start_defaults: ToolDefaults,
    custom: Vec<Color>,
    start_custom: Vec<Color>,
    format: RecordingFormat,
    gestures: Gestures,
    font_combo: Option<FontCombo>,
    export: Option<ExportJob>,
    saved: bool,
    /// A dialog request is on its way to the app.
    busy: bool,
    press: Option<Press>,
    hover: Option<usize>,
    /// The window is gone or going: the cleanup ran.
    closed: bool,
}

/// Open the editor on `clip` (C# `StopRecording`'s editor flow). On failure the
/// intermediate is left alone for the caller.
pub(super) fn open(clip: EditorClip) -> Result<(), String> {
    let s = app::settings();
    let theme = Theme::for_mode(&s.theme);
    let (cx, cy) = screen::cursor_pos();
    let monitor = screen::monitor_at(cx, cy);
    let scale = monitor.scale;
    let video = Size::new(clip.width.max(2) as f64, clip.height.max(2) as f64);
    let work = Size::new(monitor.work.width as f64, monitor.work.height as f64);
    let geometry = Geometry::new(
        scale,
        preview_box(video, work, scale, layout::CHROME_DIP),
        video,
    );
    let bounds = window_bounds(&geometry, monitor.work, scale);
    let defaults = ToolDefaults::from_settings(&s);
    let custom = parse_custom_colors(&s.custom_colors);
    let gestures = Gestures {
        undo: KeyChord::parse_gesture(&s.undo_hotkey),
        redo: KeyChord::parse_gesture(&s.redo_hotkey),
        copy: KeyChord::parse_gesture(&s.copy_hotkey),
        undo_text: s.undo_hotkey.clone(),
        redo_text: s.redo_hotkey.clone(),
    };
    let frame_size = FrameSize {
        width: geometry.video.width as u32,
        height: geometry.video.height as u32,
    };

    let (ffmpeg, input, fps) = (clip.ffmpeg.clone(), clip.path.clone(), clip.fps);
    let editor = Rc::new(RefCell::new(Editor {
        // The window, its surface, its font list and the decoder thread need the handle:
        // they are filled in once the window exists.
        hwnd: HWND::default(),
        theme,
        geometry,
        widgets: Vec::new(),
        surface: None,
        cache: AnnotationCache::default(),
        frame: None,
        frame_serial: 0,
        frame_bitmap: None,
        blur_tiles: BlurTiles::default(),
        transport: Transport::new(fps),
        annot: Annotator::new(video),
        font_combo: None,
        start_defaults: defaults.clone(),
        defaults,
        start_custom: custom.clone(),
        custom,
        format: RecordingFormat::parse(&s.record_format),
        gestures,
        export: None,
        saved: false,
        busy: false,
        press: None,
        hover: None,
        closed: false,
        clip,
    }));
    let hwnd = window::create(
        &CreateSpec {
            class: &CLASS,
            title: &loc::t("edit.title"),
            ex_style: WINDOW_EX_STYLE(0),
            style: window_style(),
            bounds,
            owner: None,
        },
        editor.clone(),
    )
    .map_err(|e| e.message())?;
    {
        let mut e = editor.borrow_mut();
        e.hwnd = hwnd;
        e.surface = Some(Surface::new(hwnd));
        e.font_combo = FontCombo::create(hwnd, scale, theme.dark, &e.defaults.text_font);
        match Player::start(hwnd, WM_APP_PREVIEW, ffmpeg, input, fps, frame_size) {
            Ok(player) => e.transport.attach(player),
            Err(reason) => {
                // The caller falls back to a plain export: keep the intermediate.
                e.closed = true;
                drop(e);
                destroy(hwnd);
                return Err(reason);
            }
        }
        e.relayout();
    }
    EDITORS.with(|e| e.borrow_mut().push((hwnd.0 as isize, editor)));
    platform::style_title_bar(hwnd, theme.dark);
    // SAFETY: showing and focusing our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(())
}

fn window_style() -> WINDOW_STYLE {
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
}

/// The window's outer bounds for `geometry`'s client size, centred in `work` (C#
/// `OnSourceInitialized`: kept on screen with its title bar reachable).
fn window_bounds(geometry: &Geometry, work: PixelRect, scale: f64) -> PixelRect {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: geometry.client.width as i32,
        bottom: geometry.client.height as i32,
    };
    let dpi = (scale * 96.0).round() as u32;
    // SAFETY: r is a valid in/out rectangle.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, window_style(), false, WINDOW_EX_STYLE(0), dpi);
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    PixelRect::new(
        work.x + ((work.width - w) / 2).max(0),
        work.y + ((work.height - h) / 2).max(0),
        w,
        h,
    )
}

fn find(window: isize) -> Option<Rc<RefCell<Editor>>> {
    EDITORS.with(|e| {
        e.borrow()
            .iter()
            .find(|(h, _)| *h == window)
            .map(|(_, ed)| ed.clone())
    })
}

/// Run `change` on the editor, unless something further up the stack has it borrowed (then
/// the dialog's answer is dropped rather than panicking).
fn with_editor(editor: &RefCell<Editor>, change: impl FnOnce(&mut Editor)) {
    match editor.try_borrow_mut() {
        Ok(mut e) => change(&mut e),
        Err(_) => app::log_error("the recording editor was busy; a dialog's answer was dropped"),
    }
}

/// Run a request the editor posted (from the app's command handling, where modal dialogs
/// may run). The editor is not borrowed while a dialog is up.
pub(super) fn run_request(window: isize, request: EditorRequest) {
    let Some(editor) = find(window) else {
        return;
    };
    let hwnd = HWND(window as *mut _);
    if editor.try_borrow_mut().is_err() {
        // The editor's own handler is further up the stack (a message it sent reached the
        // app, which drains its queue on every message): retry from its next message.
        DEFERRED.with(|d| d.borrow_mut().push((window, request)));
        // SAFETY: posting to our own window; if it is gone the request is moot.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_RETRY, WPARAM(0), LPARAM(0));
        }
        return;
    }
    match request {
        EditorRequest::SavePath { copy } => {
            let format = editor.borrow().format;
            let folder = PathBuf::from(app::settings().save_directory);
            let _ = std::fs::create_dir_all(&folder);
            let name = format!("ScreenPaste_{}", app::file_stamp());
            let path = dialogs::save_path(hwnd, &folder, &name, format);
            with_editor(&editor, |e| {
                e.busy = false;
                if let Some(path) = path {
                    e.start_export(path, copy);
                }
            });
        }
        EditorRequest::ChooseSticker => {
            let path = dialogs::open_image(hwnd);
            let loaded = path.map(|p| crate::gfx::load_image_file(&p));
            if let Some(Err(_)) = &loaded {
                platform::message_box(Some(hwnd), &loc::t("img.loadFail"), false);
            }
            with_editor(&editor, |e| {
                e.busy = false;
                if let Some(Ok(image)) = loaded {
                    e.annot.add_sticker(Arc::new(image));
                    e.changed();
                }
            });
        }
        EditorRequest::PickColor => {
            let current = editor.borrow().tool_color();
            let weak = Rc::downgrade(&editor);
            crate::ui::color_picker::open(
                crate::ui::color_picker::Request {
                    rgb: current.with_alpha(255),
                    opacity: f64::from(current.a) / 255.0,
                    anchor: None,
                    owner: Some(hwnd),
                    // The editor keeps its own swatches.
                    remember: false,
                },
                Box::new(move |picked| {
                    let Some(editor) = weak.upgrade() else { return };
                    with_editor(&editor, |e| {
                        e.busy = false;
                        if let Some(p) = picked {
                            e.color_picked(p.rgb);
                        }
                    });
                }),
            );
        }
        EditorRequest::ConfirmClose => {
            let weak = Rc::downgrade(&editor);
            // Themed and non-modal; it saves "don't ask again" itself.
            crate::ui::confirm_discard::ask(
                crate::ui::confirm_discard::Request {
                    title: None,
                    message: None,
                    confirm: None,
                    owner: Some(hwnd),
                },
                Box::new(move |discard| {
                    let Some(editor) = weak.upgrade() else { return };
                    let mut close = false;
                    with_editor(&editor, |e| {
                        e.busy = false;
                        if discard {
                            e.cleanup();
                            close = true;
                        }
                    });
                    if close {
                        destroy(hwnd);
                    }
                }),
            );
        }
        EditorRequest::ShowError(text) => platform::message_box(Some(hwnd), &text, true),
    }
}

fn destroy(hwnd: HWND) {
    // SAFETY: destroying our own window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// Close every editor (the app is exiting): each one's intermediate is deleted before this
/// returns.
pub(super) fn close_all() {
    let windows: Vec<isize> = EDITORS.with(|e| e.borrow().iter().map(|(h, _)| *h).collect());
    for window in windows {
        destroy(HWND(window as *mut _));
    }
    let pending = CLEANUPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    for cleanup in pending {
        let _ = cleanup.join();
    }
}

/// Wait for the decoder and the export to let go of the intermediate, then delete it.
fn delete_when_free(path: PathBuf, threads: Vec<JoinHandle<()>>) {
    for t in threads {
        let _ = t.join();
    }
    for _ in 0..DELETE_ATTEMPTS {
        match std::fs::remove_file(&path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => thread::sleep(DELETE_RETRY),
        }
    }
    app::log_error(&format!(
        "could not delete the intermediate recording {}",
        path.display()
    ));
}

impl Editor {
    fn invalidate(&self) {
        // SAFETY: invalidating our own window.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Video px → client px.
    fn to_client(&self) -> Matrix {
        let v = self.geometry.video;
        let k = v.width / self.clip.width.max(1) as f64;
        Matrix::scaling(k, k).then(&Matrix::translation(v.x, v.y))
    }

    /// Client px → video px.
    fn to_video(&self, p: Point) -> Point {
        self.to_client()
            .inverted()
            .map_or(p, |inverse| inverse.transform(p))
    }

    /// Rebuild the rows for the current state, place the font list and repaint.
    fn relayout(&mut self) {
        let readout = self.transport.readout();
        let state = layout::State {
            playing: self.transport.playing,
            readout,
            tool: self.annot.tool,
            can_undo: self.annot.can_undo(),
            can_redo: self.annot.can_redo(),
            defaults: &self.defaults,
            custom: &self.custom,
            format: self.format,
            exporting: self.export.as_ref().map(ExportJob::progress),
            undo_hotkey: &self.gestures.undo_text,
            redo_hotkey: &self.gestures.redo_text,
        };
        self.widgets = self.geometry.widgets(&state);
        if let Some(combo) = &self.font_combo {
            let slot = self
                .widgets
                .iter()
                .find(|w| w.look == layout::Look::FontCombo)
                .map(|w| w.rect);
            combo.place(slot);
        }
        self.invalidate();
    }

    /// Something changed: rebuild and repaint.
    fn changed(&mut self) {
        self.relayout();
    }

    /// Only the transport's readout and play glyph changed (a frame arrived): update them
    /// in place, which is cheaper than a full relayout.
    fn refresh_transport(&mut self) {
        let readout = self.transport.readout();
        let playing = self.transport.playing;
        for w in &mut self.widgets {
            match (&mut w.look, w.action) {
                (layout::Look::Time(text), _) => *text = readout.clone(),
                (layout::Look::Glyph(g), Some(layout::Action::PlayPause)) => {
                    *g = layout::play_glyph(playing);
                }
                _ => {}
            }
        }
        self.invalidate();
    }

    /// The current tool's colour (C# `ToolColor`).
    fn tool_color(&self) -> Color {
        match self.annot.tool {
            annotate::Tool::Text => self.defaults.text_color,
            annotate::Tool::Line => self.defaults.line_color,
            _ => self.defaults.shape_color,
        }
    }

    /// Give the current tool `c`, keeping its opacity (C# `OnColorPicked`).
    fn set_tool_color(&mut self, c: Color) {
        let current = self.tool_color();
        let c = screenpaste_core::recording::editor::recolored(current, c);
        match self.annot.tool {
            annotate::Tool::Text => self.defaults.text_color = c,
            annotate::Tool::Line => self.defaults.line_color = c,
            _ => self.defaults.shape_color = c,
        }
        self.changed();
    }

    /// The colour dialog chose `c`: the tool takes it and it joins the custom swatches.
    fn color_picked(&mut self, c: Color) {
        self.custom = with_custom_color(&self.custom, c, &PALETTE);
        self.set_tool_color(c);
    }

    /// Hand `request` to the app; while one is on its way, others are ignored (errors
    /// always go).
    fn request(&mut self, request: EditorRequest) {
        let error = matches!(request, EditorRequest::ShowError(_));
        if self.busy && !error {
            return;
        }
        self.busy |= !error;
        app::post(AppCommand::Recording(RecordingCommand::Editor {
            window: self.hwnd.0 as isize,
            request,
        }));
    }

    fn show_error(&mut self, text: String) {
        self.request(EditorRequest::ShowError(text));
    }

    /// Hand the requests that found this editor busy back to the app (`WM_APP_RETRY`).
    fn retry_requests(&self) {
        let window = self.hwnd.0 as isize;
        for request in take_deferred(window) {
            app::post(AppCommand::Recording(RecordingCommand::Editor {
                window,
                request,
            }));
        }
    }

    // ---------------------------------------------------------------- export ---

    /// Save (`quick`: straight into the save folder) the trimmed clip; `copy` also puts the
    /// file on the clipboard (C# `Export`).
    fn export(&mut self, quick: bool, copy: bool) {
        if self.export.is_some() || self.busy || !self.transport.has_opened() {
            return;
        }
        self.annot.commit_text(&self.defaults);
        if quick {
            let path = super::save_path(&app::settings().save_directory, self.format);
            self.start_export(path, copy);
        } else {
            self.request(EditorRequest::SavePath { copy });
        }
    }

    /// Export to `output` now.
    fn start_export(&mut self, output: PathBuf, copy: bool) {
        if self.export.is_some() || self.closed {
            return;
        }
        let ffmpeg = if self.clip.ffmpeg.is_file() {
            Some(self.clip.ffmpeg.clone())
        } else {
            super::ffmpeg::locate()
        };
        let Some(ffmpeg) = ffmpeg else {
            self.show_error(loc::t("rec.noFfmpeg"));
            return;
        };
        if let Some(dir) = output.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        self.transport.set_playing(false);
        let overlay: Vec<_> = self.annot.overlay().cloned().collect();
        let overlay = match export_job::write_overlay(&overlay, self.clip.width, self.clip.height) {
            Ok(path) => path,
            Err(e) => {
                app::log_error(&format!(
                    "rendering the recording's annotations failed: {e}"
                ));
                self.show_error(loc::tf("rec.failed", &[&e]));
                return;
            }
        };
        let (start, duration) = self.transport.trim.export_span(self.transport.duration());
        let spec = ExportSpec {
            ffmpeg,
            input: self.clip.path.clone(),
            output,
            format: self.format,
            fps: self.clip.fps,
            start,
            duration,
            overlay,
            blurs: self.annot.blur_regions(),
        };
        let overlay_path = spec.overlay.clone();
        match ExportJob::start(self.hwnd, WM_APP_EXPORT, spec, copy) {
            Ok(job) => self.export = Some(job),
            Err(e) => {
                if let Some(png) = overlay_path {
                    let _ = std::fs::remove_file(png);
                }
                self.show_error(loc::tf("rec.failed", &[&e]));
            }
        }
        self.changed();
    }

    /// The export worker posted progress or its outcome.
    fn on_export_event(&mut self) {
        let Some(result) = self.export.as_ref().and_then(ExportJob::take_result) else {
            self.changed();
            return;
        };
        let Some(job) = self.export.take() else {
            return;
        };
        match result {
            Ok(()) => {
                self.saved = true;
                self.persist_settings();
                if job.copy {
                    // An animated GIF cannot ride the clipboard as an image: the file goes
                    // instead (C# `SetFileDropList`); the file is saved regardless.
                    let _ = clipboard::set_files(Some(self.hwnd), &[job.output.as_path()]);
                }
                app::post(AppCommand::Recording(RecordingCommand::Saved(Ok(job
                    .output
                    .clone()))));
                self.close_now();
            }
            Err(ExportError::Cancelled) => self.changed(),
            Err(ExportError::Failed(reason)) => {
                app::log_error(&format!("exporting the recording failed: {reason}"));
                self.show_error(loc::tf("rec.failed", &[&"ffmpeg"]));
                self.changed();
            }
        }
    }

    /// The format and the tools' look flow back to the settings after a save, as the
    /// capture editor's do (C# `PersistToolSettings`). Only what changed here is written,
    /// over the current settings.
    fn persist_settings(&self) {
        let start = self.start_defaults.clone();
        let edited = self.defaults.clone();
        let custom = (self.custom != self.start_custom)
            .then(|| (self.start_custom.clone(), self.custom.clone()));
        let format = self.format.token().to_owned();
        app::update_settings(move |s| {
            if edited != start {
                let current = ToolDefaults::from_settings(s);
                ToolDefaults::merge(&start, &edited, &current).write_to(s);
            }
            if let Some((start, now)) = custom {
                // Merge, not overwrite: a capture may have changed the swatches meanwhile.
                use screenpaste_core::editor::custom_colors;
                let current = custom_colors::read(&s.custom_colors);
                s.custom_colors =
                    custom_colors::to_settings(&custom_colors::merge(&start, &now, &current));
            }
            s.record_format = format;
        });
    }

    // --------------------------------------------------------------- closing ---

    /// The title bar's close, Cancel, or Esc with nothing left to drop (C# `OnClosing`):
    /// closing mid-export cancels it; closing an unsaved take asks first, unless the user
    /// said not to.
    fn request_close(&mut self) {
        if let Some(job) = &self.export {
            job.cancel();
            self.close_now();
            return;
        }
        if !self.saved && self.transport.is_ready() && app::settings().confirm_discard_edits {
            self.request(EditorRequest::ConfirmClose);
            return;
        }
        self.close_now();
    }

    fn close_now(&mut self) {
        self.cleanup();
        destroy(self.hwnd);
    }

    /// Stop the decoder and any export, and delete the intermediate once they let go of it
    /// (C# `OnClosed`). Runs once, whichever way the window goes.
    fn cleanup(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let me = self.hwnd.0 as isize;
        EDITORS.with(|e| e.borrow_mut().retain(|(h, _)| *h != me));
        drop(take_deferred(me));
        self.font_combo = None;
        let mut threads: Vec<JoinHandle<()>> = Vec::new();
        threads.extend(self.transport.stop_player());
        threads.extend(self.export.take().and_then(ExportJob::abandon));
        let path = self.clip.path.clone();
        let spawned = thread::Builder::new()
            .name("ScreenPaste editor cleanup".to_owned())
            .spawn({
                let path = path.clone();
                move || delete_when_free(path, threads)
            });
        match spawned {
            Ok(handle) => CLEANUPS.with(|c| {
                let mut c = c.borrow_mut();
                c.retain(|t| !t.is_finished());
                c.push(handle);
            }),
            Err(e) => app::log_error(&format!(
                "could not delete the intermediate recording {} ({e})",
                path.display()
            )),
        }
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint/EndPaint on our own window during WM_PAINT.
        unsafe {
            BeginPaint(self.hwnd, &mut ps);
        }
        if let Some(mut surface) = self.surface.take() {
            let back = self.theme.window;
            surface.draw(back, |painter, generation| {
                render::paint(self, painter, generation)
            });
            self.surface = Some(surface);
        }
        // SAFETY: pairs with BeginPaint above.
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    /// The decoder thread posted: the clip's length, a frame, or the end of playback.
    fn on_preview(&mut self) {
        let inbox = self.transport.take_inbox();
        let opened = inbox.opened.is_some();
        if let Some(duration) = inbox.opened {
            self.transport.opened(duration);
        }
        if let Some(frame) = inbox.frame {
            self.transport.on_frame(frame.time);
            self.frame = Some(frame.image);
            self.frame_serial = self.frame_serial.wrapping_add(1);
        }
        if inbox.stopped {
            self.transport.on_stopped();
        }
        if opened {
            self.changed();
        } else {
            self.refresh_transport();
        }
    }
}
