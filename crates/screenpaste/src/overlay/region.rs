//! Adjusting the chosen region while editing, and the right-click rule (C#
//! `CaptureOverlayWindow.Region.cs`). The 8 handles resize it (Ctrl: about the centre; Space
//! held: move it instead) and dragging the interior with no tool moves it (Shift: along one
//! axis only). The arrows move it a pixel, Ctrl+arrows grow and Shift+arrows shrink it.
//! Annotations are overlay-local, so they stay glued to the screenshot content as it moves.
//!
//! A right-click undoes the innermost thing in progress ([`right_click_policy`]): framing,
//! it cancels the drag or leaves; editing, it finishes a line strip, ends the text, lets a
//! fill tool mark an area, deselects, drops the tool and finally discards the region to frame
//! again.

use screenpaste_core::capture::overlay_key_router::OverlayPhase;
use screenpaste_core::editor::area_mark;
use screenpaste_core::editor::axis_lock;
use screenpaste_core::editor::handle_geometry;
use screenpaste_core::editor::region_nudge;
use screenpaste_core::editor::right_click_policy::{self, RightClickAction, RightClickContext};
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{Point, Rect};
use screenpaste_core::input::key::{Key, ModifierKeys};

use super::dialogs::{self, Question};
use super::editor::MIN_SHAPE_SIZE;
use super::{MIN_REGION, Overlay, Phase, left_button_down, snap};
use crate::win as platform;
use crate::win::screen;

/// Adjusting the chosen region while editing.
#[derive(Debug, Clone, Copy)]
pub(super) enum RegionDrag {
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

/// The handle of `region` under `p`, if any.
pub(super) fn handle_at(region: Rect, p: Point, size: f64) -> Option<usize> {
    handle_geometry::place(region, size, false)
        .iter()
        .position(|t| {
            Rect::new(t.x, t.y, size, size)
                .inflate(2.0, 2.0)
                .contains(p)
        })
}

impl Overlay {
    /// The area is chosen: annotate it. Snipaste-style, no tool is preselected; dragging
    /// inside the region moves it, the handles resize it.
    pub(super) fn enter_editing(&mut self, r: Rect) {
        self.phase = Phase::Editing;
        self.toolbar_hidden = false;
        self.selection = Rect::EMPTY;
        let r = snap(r).intersect(&self.bounds());
        let r = if r.is_empty() { self.bounds() } else { r };
        self.editor.select_tool(ToolKind::None);
        self.apply_region(r);
    }

    /// Apply a new region and lay out what depends on it.
    pub(super) fn apply_region(&mut self, r: Rect) {
        let r = snap(r);
        if r == self.selection {
            return;
        }
        self.editor.finish_strip(); // its points stay where they were drawn
        self.selection = r;
        self.editor.set_region(r);
        self.editor.clamp_magnifier_sources();
        self.place_toolbar();
        self.invalidate();
    }

    /// A press on a region handle.
    pub(super) fn begin_region_resize(&mut self, handle: usize, p: Point) {
        self.editor.commit_text();
        self.region_drag = Some(RegionDrag::Resize {
            handle,
            start: self.selection,
            grab: p,
        });
    }

    /// A press on the region with no tool and nothing under it: move the region.
    pub(super) fn begin_region_move(&mut self, p: Point) {
        self.region_drag = Some(RegionDrag::Move {
            start: self.selection,
            grab: p,
        });
    }

    /// The pointer moved with a region drag going on.
    pub(super) fn region_drag_to(&mut self, p: Point) {
        let Some(drag) = self.region_drag else {
            return;
        };
        let bounds = self.bounds();
        let modifiers = platform::modifiers();
        let r = match drag {
            RegionDrag::Move { start, grab } => {
                let (dx, dy) = (p.x - grab.x, p.y - grab.y);
                let (dx, dy) = if modifiers.contains(ModifierKeys::SHIFT) {
                    axis_lock::apply(dx, dy)
                } else {
                    (dx, dy)
                };
                let x = (start.x + dx.round()).clamp(0.0, (bounds.width - start.width).max(0.0));
                let y = (start.y + dy.round()).clamp(0.0, (bounds.height - start.height).max(0.0));
                Rect::new(x, y, start.width, start.height)
            }
            RegionDrag::Resize { handle, grab, .. } if self.space_held => {
                // Space held: move rather than resize, and resize from there once let go.
                let moved = handle_geometry::clamp_into(
                    self.selection.offset(p.x - grab.x, p.y - grab.y),
                    bounds,
                    MIN_REGION,
                );
                self.region_drag = Some(RegionDrag::Resize {
                    handle,
                    start: snap(moved),
                    grab: p,
                });
                moved
            }
            RegionDrag::Resize {
                handle,
                start,
                grab,
            } => {
                let (dx, dy) = (p.x - grab.x, p.y - grab.y);
                if modifiers.contains(ModifierKeys::CONTROL) {
                    handle_geometry::drag_edges_symmetric(start, handle, dx, dy, MIN_REGION, bounds)
                } else {
                    handle_geometry::drag_edges(start, handle, dx, dy, MIN_REGION, bounds)
                }
            }
        };
        self.apply_region(r);
    }

    /// Arrows: move, grow or shrink the region by a pixel. Like a mouse move, this is not
    /// recorded in the history.
    pub(super) fn nudge_region(&mut self, key: Key, modifiers: ModifierKeys) {
        if self.phase != Phase::Editing {
            return;
        }
        let r = region_nudge::apply(self.selection, key, modifiers, self.bounds(), MIN_REGION);
        self.apply_region(r);
    }

    // ------------------------------------------------------------ right-click ---

    pub(super) fn on_right_up(&mut self, p: Point) {
        self.keys.taps.cancel();
        if self.toolbar.as_ref().is_some_and(|t| t.contains(p)) {
            self.toolbar_right_click(p);
            return;
        }
        if self.toolbar.as_ref().is_some_and(|t| t.drop_down_open()) {
            return;
        }
        if self.editor.text.as_ref().is_some_and(|t| t.contains(p)) {
            return; // the text box keeps its own right-clicks
        }
        let action = right_click_policy::decide(RightClickContext {
            phase: match self.phase {
                Phase::Selecting => OverlayPhase::Selecting,
                Phase::Editing => OverlayPhase::Editing,
            },
            dragging: left_button_down(),
            text_active: self.editor.text.is_some(),
            line_strip_active: self.editor.strip.is_some(),
            has_selection: self.editor.selected.is_some(),
            tool: self.editor.tool,
            has_annotations: self.editor.has_annotations(),
            inside_region: self.selection.contains(p),
            auto_detect_available: self.elements.is_some(),
        });
        self.run_right_click(action, p);
        self.refresh();
    }

    fn run_right_click(&mut self, action: RightClickAction, p: Point) {
        match action {
            RightClickAction::None => {}
            RightClickAction::CancelDrag => self.cancel_selecting_drag(),
            RightClickAction::FinishLineStrip => self.editor.finish_strip(),
            RightClickAction::CommitText => self.editor.commit_text(),
            RightClickAction::Deselect => self.editor.deselect(),
            RightClickAction::AutoMarkElement => self.mark_element_at(p),
            RightClickAction::MarkWholeArea => self.editor.mark_whole_area(),
            RightClickAction::DropTool => self.editor.select_tool(ToolKind::None),
            RightClickAction::ConfirmThenReturn => {
                dialogs::confirm_then(self, Question::Reselect, |o| o.return_to_selecting())
            }
            RightClickAction::ReturnToSelecting => self.return_to_selecting(),
            RightClickAction::Abort => self.close(),
        }
    }

    /// Right-click inside the region with a fill tool: mark the UI element under `p`. With
    /// nothing detected there, the tool is finished, as any other tool's would be.
    fn mark_element_at(&mut self, p: Point) {
        match self.element_rect_at(p) {
            Some(area) => self.editor.mark_area(area),
            None => self.editor.select_tool(ToolKind::None),
        }
    }

    /// The deepest detected UI element under `p`, cut to the region (overlay-local).
    fn element_rect_at(&self, p: Point) -> Option<Rect> {
        let elements = self.elements.as_ref()?;
        let (lx, ly) = (p.x.round() as i32, p.y.round() as i32);
        let w = screen::window_at(&self.windows, lx, ly)?;
        let (ox, oy) = (self.screen.x as f64, self.screen.y as f64);
        let window = w.bounds.to_rect().offset(ox, oy);
        let chain = elements.candidates_at(w.hwnd, window, lx + self.screen.x, ly + self.screen.y);
        let region = self.selection.offset(ox, oy);
        area_mark::element_in_region(&chain, region, MIN_SHAPE_SIZE)
            .map(|r| r.offset(self.selection.x, self.selection.y))
    }

    /// Discard the region together with every annotation and their undo history, and go back
    /// to framing a new one, so the next right-click leaves.
    pub(super) fn return_to_selecting(&mut self) {
        self.editor.reset();
        self.editor.select_tool(ToolKind::None);
        self.phase = Phase::Selecting;
        self.selection = Rect::EMPTY;
        self.toolbar = None;
        self.region_drag = None;
        self.cursor = self.cursor_local();
        self.update_detect();
        self.invalidate();
    }

    /// Esc while editing: leave, asking first (a chosen region counts as work too).
    pub(super) fn confirm_close(&mut self) {
        self.editor.commit_text();
        dialogs::confirm_then(self, Question::Discard, |o| o.close());
    }
}
