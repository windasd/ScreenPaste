//! The editor's input (C# `RecordingEditorWindow` event handlers): its window messages, the
//! pointer over the buttons, the timeline and the video, the mouse wheel over a sticker, and
//! the keys.

use screenpaste_core::geom::Point;
use screenpaste_core::input::key::{Key, ModifierKeys};
use screenpaste_core::input::key_chord::KeyChord;
use screenpaste_core::recording::editor::without_custom_color;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CBN_CLOSEUP, CBN_SELCHANGE, HTCLIENT, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL,
    IDC_SIZEWE, LoadCursorW, SetCursor, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP,
    WM_SETCURSOR, WM_SIZE, WM_SYSKEYDOWN,
};
use windows::core::PCWSTR;

use super::annotate::Tool;
use super::layout::{self, Action, SliderId};
use super::{
    Editor, EditorRequest, Press, WM_APP_EXPORT, WM_APP_PREVIEW, WM_APP_RETRY, font_combo,
};
use crate::win::window::{Handler, point_of};
use crate::win::{self as platform, screen};

fn load_cursor(id: PCWSTR) {
    // SAFETY: loading and setting a system cursor.
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

fn shift_held() -> bool {
    platform::modifiers().contains(ModifierKeys::SHIFT)
}

impl Handler for Editor {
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
            WM_MOUSELEAVE => {
                self.hover = None;
                self.invalidate();
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.on_left_down(local()),
            WM_LBUTTONUP => self.on_left_up(local()),
            WM_RBUTTONUP => self.on_right_up(local()),
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                let (x, y) = point_of(lparam);
                self.on_wheel(x, y, delta);
            }
            WM_CAPTURECHANGED => self.on_capture_lost(),
            WM_KEYDOWN => {
                if !self.on_key(Key::from_vk(wparam.0 as u32), platform::modifiers()) {
                    return None;
                }
            }
            // Only the user's gestures (say Alt+Z); Alt+F4 and the system menu stay Windows'.
            WM_SYSKEYDOWN => {
                if !self.on_gesture(Key::from_vk(wparam.0 as u32), platform::modifiers()) {
                    return None;
                }
            }
            // Shift snaps a line preview to 45°: show the change at once.
            WM_KEYUP => self.invalidate(),
            WM_CHAR => {
                if let Some(c) = char::from_u32(wparam.0 as u32) {
                    self.on_char(c);
                }
            }
            WM_COMMAND => self.on_command(wparam),
            WM_APP_PREVIEW => self.on_preview(),
            WM_APP_EXPORT => self.on_export_event(),
            WM_APP_RETRY => self.retry_requests(),
            WM_CLOSE => self.request_close(),
            WM_DESTROY => self.cleanup(),
            // Keep the physical size when dragged onto a monitor of another scale.
            WM_DPICHANGED => {}
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

impl Editor {
    /// Ask for a `WM_MOUSELEAVE`, to drop the hover highlight when the pointer leaves.
    fn track_leave(&self) {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: a sized request for our own window.
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    /// The pointer in client px, now.
    fn client_cursor(&self) -> Point {
        let (x, y) = screen::cursor_pos();
        self.screen_to_client(x, y)
    }

    fn screen_to_client(&self, x: i32, y: i32) -> Point {
        let mut p = POINT { x, y };
        // SAFETY: p is a valid in/out point for our own window.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        Point::new(p.x as f64, p.y as f64)
    }

    fn set_cursor(&self) {
        let p = self.client_cursor();
        let timeline = self.geometry.timeline;
        let id = if matches!(self.press, Some(Press::Timeline)) && self.transport.is_dragging() {
            if self.transport.over_handle(p.x - timeline.x, timeline.width) {
                IDC_SIZEWE
            } else {
                IDC_ARROW
            }
        } else if layout::hit(&self.widgets, p).is_some() {
            IDC_HAND
        } else if self.export.is_none()
            && timeline.contains(p)
            && self.transport.over_handle(p.x - timeline.x, timeline.width)
        {
            IDC_SIZEWE
        } else if self.export.is_none() && self.geometry.video.contains(p) {
            let v = self.to_video(p);
            if matches!(self.press, Some(Press::Video)) && self.annot.is_dragging()
                || self.annot.annotation_at(v).is_some()
            {
                IDC_SIZEALL
            } else if self.annot.tool == Tool::Text {
                IDC_IBEAM
            } else if self.annot.tool.draws() {
                IDC_CROSS
            } else {
                IDC_ARROW
            }
        } else {
            IDC_ARROW
        };
        load_cursor(id);
    }

    // ------------------------------------------------------------- pointer ---

    fn on_left_down(&mut self, p: Point) {
        // SAFETY: capturing the mouse for our own window (released on button up) and taking
        // the focus back from the font list.
        unsafe {
            SetCapture(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
        self.press = None;
        if let Some(i) = layout::hit(&self.widgets, p) {
            let w = &self.widgets[i];
            if let Some(Action::Slider(id)) = w.action {
                let rect = w.rect;
                self.press = Some(Press::Slider(id, rect));
                self.slide(id, rect, p.x);
            } else {
                self.press = Some(Press::Widget(i));
                self.invalidate();
            }
            return;
        }
        if self.export.is_some() {
            return;
        }
        let timeline = self.geometry.timeline;
        if timeline.contains(p) {
            if self.transport.press(p.x - timeline.x, timeline.width) {
                self.press = Some(Press::Timeline);
                self.refresh_transport();
            }
            return;
        }
        if self.geometry.video.contains(p) {
            self.annot.press(self.to_video(p), &self.defaults);
            self.press = Some(Press::Video);
            self.changed();
        }
    }

    fn on_mouse_move(&mut self, p: Point) {
        self.track_leave();
        match self.press {
            Some(Press::Slider(id, rect)) => self.slide(id, rect, p.x),
            Some(Press::Timeline) => {
                let timeline = self.geometry.timeline;
                self.transport.drag_to(p.x - timeline.x, timeline.width);
                self.refresh_transport();
            }
            Some(Press::Video) => {
                self.annot.drag_to(self.to_video(p));
                self.invalidate();
            }
            Some(Press::Widget(_)) | None => {}
        }
        let hover = layout::hit(&self.widgets, p);
        if hover != self.hover {
            self.hover = hover;
            self.invalidate();
        }
    }

    fn on_left_up(&mut self, p: Point) {
        let press = self.press.take();
        // SAFETY: releasing our own capture (its WM_CAPTURECHANGED finds nothing pressed).
        unsafe {
            let _ = ReleaseCapture();
        }
        match press {
            Some(Press::Widget(i)) => {
                let action = self.widgets.get(i).and_then(|w| w.action);
                match action {
                    Some(action) if layout::hit(&self.widgets, p) == Some(i) => self.act(action),
                    _ => self.invalidate(),
                }
            }
            Some(Press::Timeline) => {
                self.transport.release();
                self.refresh_transport();
            }
            Some(Press::Video) => {
                self.annot
                    .release(self.to_video(p), shift_held(), &self.defaults);
                self.changed();
            }
            Some(Press::Slider(..)) | None => {}
        }
    }

    /// The capture went elsewhere mid-press: finish what the press was doing.
    fn on_capture_lost(&mut self) {
        match self.press.take() {
            Some(Press::Timeline) => self.transport.release(),
            Some(Press::Video) => {
                let p = self.to_video(self.client_cursor());
                self.annot.release(p, false, &self.defaults);
                self.changed();
            }
            _ => {}
        }
    }

    /// A right-click on a custom swatch removes it (C# `RemoveCustomColor`).
    fn on_right_up(&mut self, p: Point) {
        let Some(i) = layout::hit(&self.widgets, p) else {
            return;
        };
        if let (true, Some(Action::Color(c))) = (self.widgets[i].removable, self.widgets[i].action)
        {
            self.custom = without_custom_color(&self.custom, c);
            self.changed();
        }
    }

    /// The wheel over a sticker resizes it (C# sticker `MouseWheel`); `x`, `y` are screen
    /// px.
    fn on_wheel(&mut self, x: i32, y: i32, delta: i16) {
        let p = self.screen_to_client(x, y);
        if self.export.is_some() || delta == 0 || !self.geometry.video.contains(p) {
            return;
        }
        if self.annot.wheel(self.to_video(p), delta > 0) {
            self.changed();
        }
    }

    /// Set a slider's value from the pointer at `x`.
    fn slide(&mut self, id: SliderId, rect: screenpaste_core::geom::Rect, x: f64) {
        let (min, max) = id.range();
        let value = layout::slider_value(rect, x, min, max);
        let d = &mut self.defaults;
        let slot = match id {
            SliderId::TextSize => &mut d.text_size,
            SliderId::ShapeWidth => &mut d.shape_width,
            SliderId::LineWidth => &mut d.line_width,
            SliderId::BlurStrength if self.annot.tool == Tool::Mosaic => &mut d.mosaic_strength,
            SliderId::BlurStrength => &mut d.gaussian_strength,
        };
        if *slot != value {
            *slot = value;
            self.changed();
        }
    }

    /// Pick `tool` (or drop it when it is the current one); the sticker tool asks for an
    /// image right away when there is none yet (C# `SelectTool`).
    fn select_tool(&mut self, tool: Tool) {
        self.annot.select_tool(tool, &self.defaults);
        if self.annot.tool == Tool::Text {
            if let Some(combo) = &self.font_combo {
                combo.select(&self.defaults.text_font);
            }
        }
        if self.annot.tool == Tool::Sticker && !self.annot.has_sticker() {
            self.choose_sticker();
        }
    }

    fn choose_sticker(&mut self) {
        self.transport.set_playing(false);
        self.request(EditorRequest::ChooseSticker);
    }

    /// A widget was clicked.
    fn act(&mut self, action: Action) {
        let d = &mut self.defaults;
        match action {
            Action::Bold => d.text_bold = !d.text_bold,
            Action::Italic => d.text_italic = !d.text_italic,
            Action::Strike => d.text_strikethrough = !d.text_strikethrough,
            Action::ShapeKind(kind) => d.shape_kind = kind,
            Action::ShapeFilled(filled) => d.shape_filled = filled,
            Action::ArrowStart => d.line_arrow_start = !d.line_arrow_start,
            Action::ArrowEnd => d.line_arrow_end = !d.line_arrow_end,
            Action::PlayPause => self.transport.toggle(),
            Action::Tool(tool) => self.select_tool(tool),
            Action::Undo => self.annot.undo(&self.defaults),
            Action::Redo => self.annot.redo(&self.defaults),
            Action::Color(c) => self.set_tool_color(c),
            Action::MoreColors => self.request(EditorRequest::PickColor),
            Action::ChooseSticker => self.choose_sticker(),
            Action::Slider(_) => {}
            Action::Format(format) => self.format = format,
            Action::Save => self.export(false, false),
            Action::QuickSave => self.export(true, false),
            Action::Cancel => self.request_close(),
            Action::CancelExport => {
                if let Some(job) = &self.export {
                    job.cancel();
                }
            }
        }
        if !self.closed {
            self.changed();
        }
    }

    /// The font list chose a family, or closed its drop-down.
    fn on_command(&mut self, wparam: WPARAM) {
        let id = (wparam.0 & 0xFFFF) as u16;
        let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
        if id != font_combo::CONTROL_ID {
            return;
        }
        match code {
            CBN_SELCHANGE => {
                if let Some(family) = self.font_combo.as_ref().and_then(|c| c.selection()) {
                    self.defaults.text_font = family;
                    self.invalidate();
                }
            }
            // Typing goes on in the text being edited (C# `RefocusText`).
            CBN_CLOSEUP => {
                // SAFETY: focusing our own window.
                unsafe {
                    let _ = SetFocus(Some(self.hwnd));
                }
            }
            _ => {}
        }
    }

    // ----------------------------------------------------------------- keys ---

    fn commit_text(&mut self) {
        self.annot.commit_text(&self.defaults);
        self.changed();
    }

    /// The undo / redo / copy hotkeys; true when `key` was one.
    fn on_gesture(&mut self, key: Key, modifiers: ModifierKeys) -> bool {
        if self.export.is_some() || self.annot.is_typing() {
            return false;
        }
        let is = |g: Option<KeyChord>| g.is_some_and(|g| g.matches(key, modifiers));
        if is(self.gestures.undo) {
            self.annot.undo(&self.defaults);
        } else if is(self.gestures.redo) {
            self.annot.redo(&self.defaults);
        } else if is(self.gestures.copy) {
            // Copy = quick-export to the save folder and put the FILE on the clipboard (an
            // animated GIF can't ride the clipboard as an image), then close.
            self.export(true, true);
        } else {
            return false;
        }
        self.changed();
        true
    }

    /// A key press (C# `OnKeyDown`); false when it is not the editor's.
    fn on_key(&mut self, key: Key, modifiers: ModifierKeys) -> bool {
        if let Some(job) = &self.export {
            if key == Key::Escape {
                job.cancel();
            }
            return true;
        }
        // While typing an annotation only the commit keys act; the text comes as WM_CHAR.
        if self.annot.is_typing() {
            let shift = modifiers.contains(ModifierKeys::SHIFT);
            match key {
                Key::Escape => self.commit_text(),
                Key::Return if !shift => self.commit_text(),
                _ => {}
            }
            return true;
        }
        if self.on_gesture(key, modifiers) {
            return true;
        }
        match key {
            Key::Delete if self.annot.has_selection() => {
                self.annot.delete_selected();
            }
            Key::Space => self.transport.toggle(),
            // Esc walks outward: deselect the annotation → drop the tool → close.
            Key::Escape => {
                if self.annot.has_selection() {
                    self.annot.deselect();
                } else if self.annot.tool != Tool::None {
                    self.select_tool(self.annot.tool);
                } else {
                    self.request_close();
                    return true;
                }
            }
            Key::Left => self.transport.step(-1),
            Key::Right => self.transport.step(1),
            Key::Home => self.transport.jump(false),
            Key::End => self.transport.jump(true),
            Key::I => self.transport.mark(false),
            Key::O => self.transport.mark(true),
            // Save is the default button.
            Key::Return if modifiers == ModifierKeys::NONE => self.export(false, false),
            _ => return false,
        }
        if !self.closed {
            self.changed();
        }
        true
    }

    fn on_char(&mut self, c: char) {
        if self.annot.is_typing() {
            self.annot.type_char(c);
            self.invalidate();
        }
    }
}
