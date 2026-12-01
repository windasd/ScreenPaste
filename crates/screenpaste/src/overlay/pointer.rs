//! The mouse in the overlay: which layer a press goes to (the toolbar, the selected
//! annotation's handles, the region's handles, the annotations and tools, the region), the
//! wheel, the middle button, and the cursor shape (C# hit-testing of the overlay's layers).

use screenpaste_core::editor::output_action::OutputAction;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::Point;
use screenpaste_core::input::key::ModifierKeys;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
    IDC_SIZEWE, LoadCursorW, SetCursor,
};
use windows::core::PCWSTR;

use super::editor::{HandleKind, Press};
use super::region::{RegionDrag, handle_at};
use super::{Overlay, Phase, left_button_down};
use crate::app;
use crate::win as platform;

fn load_cursor(id: PCWSTR) {
    // SAFETY: loading and setting a system cursor.
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

impl Overlay {
    pub(super) fn on_mouse_move(&mut self, p: Point) {
        self.cursor = p;
        self.loupe.visible = true;
        let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
        match self.phase {
            Phase::Selecting => self.framing_move(p),
            Phase::Editing => {
                if self.toolbar.as_mut().is_some_and(|t| t.dragging()) {
                    if let Some(t) = &mut self.toolbar {
                        t.drag_to(p);
                    }
                } else if self.toolbar.as_ref().is_some_and(|t| t.capturing()) {
                    let changes = self.toolbar.as_mut().and_then(|t| t.slider_to(p));
                    if let Some(change) = changes {
                        self.on_toolbar(change);
                    }
                } else if self.region_drag.is_some() {
                    self.region_drag_to(p);
                } else if self.editor.drag.is_some() {
                    self.editor.drag_to(p, shift);
                } else {
                    self.editor.strip_hover(p);
                    if let Some(t) = &mut self.toolbar {
                        if t.set_hover(p) {
                            self.start_timer(super::TIMER_TOOLTIP, 600);
                        }
                    }
                }
            }
        }
        self.invalidate();
    }

    pub(super) fn on_left_down(&mut self, p: Point, double: bool) {
        self.cursor = p;
        self.keys.taps.cancel();
        self.editor.commit_nudge();
        self.editor.history.seal();
        match self.phase {
            Phase::Selecting => self.framing_down(p),
            Phase::Editing => self.editing_down(p, double),
        }
        self.refresh();
    }

    fn editing_down(&mut self, p: Point, double: bool) {
        // SAFETY: capturing the mouse for our own window; released on button up.
        unsafe {
            SetCapture(self.hwnd);
        }
        let modifiers = platform::modifiers();
        let shift = modifiers.contains(ModifierKeys::SHIFT);
        let ctrl = modifiers.contains(ModifierKeys::CONTROL);
        if let Some(t) = &mut self.toolbar {
            if t.contains(p) {
                if let Some(action) = t.press(p) {
                    self.on_toolbar(action);
                }
                return;
            }
            if t.drop_down_open() {
                t.close_drop_down();
                return;
            }
        }
        let size = self.handle_size(self.selection);
        if self.editor.text.is_none() {
            if let Some(spot) = self.editor.handle_at(p, size) {
                self.editor.begin_handle(spot, p);
                return;
            }
        }
        if let Some(handle) = handle_at(self.selection, p, size) {
            self.begin_region_resize(handle, p);
            return;
        }
        if !self.selection.contains(p) {
            self.editor.commit_text();
            return;
        }
        if self.editor.press(p, shift, ctrl, double) == Press::Empty {
            let action =
                OutputAction::parse(&app::settings().double_click_action, OutputAction::Copy);
            if double && action != OutputAction::None {
                self.region_drag = None;
                self.run_output_action(action);
            } else {
                self.begin_region_move(p);
            }
        }
    }

    pub(super) fn on_left_up(&mut self, p: Point) {
        self.cursor = p;
        self.keys.taps.cancel();
        match self.phase {
            Phase::Selecting => self.framing_up(p),
            Phase::Editing => {
                // SAFETY: releasing our own capture.
                unsafe {
                    let _ = ReleaseCapture();
                }
                let shift = platform::modifiers().contains(ModifierKeys::SHIFT);
                if let Some(t) = &mut self.toolbar {
                    t.release();
                }
                if self.region_drag.take().is_some() {
                    self.place_toolbar();
                } else if self.editor.drag.is_some() {
                    self.editor.release(p, shift);
                }
            }
        }
        self.editor.history.seal();
        self.refresh();
    }

    /// A middle-click inside the area runs the middle-click action; left alone on the
    /// toolbar, while typing, and while the left button holds a drag.
    pub(super) fn on_middle_down(&mut self, p: Point) {
        self.keys.taps.cancel();
        if self.phase != Phase::Editing || left_button_down() {
            return;
        }
        if self
            .toolbar
            .as_ref()
            .is_some_and(|t| t.contains(p) || t.drop_down_open())
        {
            return;
        }
        if let Some(t) = &mut self.editor.text {
            // A middle-click in the text being typed pastes the clipboard's text.
            if t.contains(p) {
                if let Some(crate::win::clipboard::ClipContent::Text(text)) =
                    crate::win::clipboard::read(Some(self.hwnd))
                {
                    t.insert(&text.replace("\r\n", "\n"));
                    self.invalidate();
                }
            }
            return;
        }
        if !self.selection.contains(p) {
            return;
        }
        let action = OutputAction::parse(&app::settings().middle_click_action, OutputAction::Pin);
        self.run_output_action(action);
    }

    /// The wheel: the detection level while framing; while editing it re-zooms a selected
    /// magnifier, Shift+wheel scales a selected shape, and the wheel steps the tool's width.
    /// The toolbar keeps its own wheel (its swatches step the opacity, its sliders their
    /// value).
    pub(super) fn on_wheel(&mut self, delta: i32) {
        self.keys.taps.cancel();
        let direction = delta.signum();
        if direction == 0 {
            return;
        }
        let p = self.cursor_local();
        self.cursor = p; // the pointer may have moved without a WM_MOUSEMOVE (a key nudge)
        match self.phase {
            Phase::Selecting => self.on_detect_wheel(delta),
            Phase::Editing => {
                if self
                    .toolbar
                    .as_ref()
                    .is_some_and(|t| t.contains(p) || t.drop_down_open())
                {
                    let action = self.toolbar.as_mut().and_then(|t| t.wheel(p, direction));
                    if let Some(action) = action {
                        self.on_toolbar(action);
                    }
                } else {
                    self.on_editing_wheel(direction);
                }
            }
        }
        self.refresh();
    }

    /// The cursor for where the pointer is.
    pub(super) fn set_cursor(&self) {
        let p = self.cursor;
        if self.phase == Phase::Selecting {
            load_cursor(IDC_CROSS);
            return;
        }
        if let Some(t) = &self.toolbar {
            if t.contains(p) || t.drop_down_open() {
                load_cursor(if t.over_control(p) {
                    IDC_HAND
                } else {
                    IDC_SIZEALL
                });
                return;
            }
        }
        let size = self.handle_size(self.selection);
        let annotation_handle = self.editor.handle_at(p, size);
        let handle = match &self.region_drag {
            Some(RegionDrag::Resize { handle, .. }) => Some(*handle),
            Some(RegionDrag::Move { .. }) => {
                load_cursor(IDC_SIZEALL);
                return;
            }
            None if annotation_handle.is_some() => annotation_handle.map(|h| h.index),
            None => handle_at(self.selection, p, size),
        };
        use screenpaste_core::editor::handle_geometry as hg;
        let id = match handle {
            Some(_) if annotation_handle.is_some_and(|h| h.kind == HandleKind::Point) => {
                IDC_SIZEALL
            }
            Some(hg::NW | hg::SE) => IDC_SIZENWSE,
            Some(hg::NE | hg::SW) => IDC_SIZENESW,
            Some(hg::N | hg::S) => IDC_SIZENS,
            Some(_) => IDC_SIZEWE,
            None => self.interior_cursor(p),
        };
        load_cursor(id);
    }

    /// Inside the region: a move hint over what a press would pick up, else the tool's.
    fn interior_cursor(&self, p: Point) -> PCWSTR {
        if !self.selection.contains(p) {
            return IDC_ARROW;
        }
        let e = &self.editor;
        if e.text.as_ref().is_some_and(|t| t.contains(p)) {
            return IDC_IBEAM;
        }
        let grabbable = e.strip.is_none()
            && e.tool != ToolKind::Eraser
            && (e.grabbable_at(p).is_some() || e.magnify_source_at(p).is_some());
        match e.tool {
            _ if grabbable => IDC_SIZEALL,
            ToolKind::None => IDC_SIZEALL,
            ToolKind::Text => IDC_IBEAM,
            ToolKind::Sticker => IDC_ARROW,
            _ => IDC_CROSS,
        }
    }
}
