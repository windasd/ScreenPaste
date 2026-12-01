//! The snip context (C# `CaptureOverlayWindow.History.cs`): what a capture knows beyond its
//! own screenshot. ` or ! shows or hides the pointer as it was when the capture began
//! (remembered across captures); R / Shift+R step through the areas of the last successful
//! snips ([`SnipRegionHistory`]); , / . replay those snips, their annotations flattened into
//! the screenshot ([`SnipRecordStore`]), and '.' past the newest returns to this capture's own
//! screen; F5 captures the screen afresh from under the overlay, keeping the area and the
//! annotations. Every successful output records the snip for both histories.
//!
//! The histories outlive a capture: they live here for the app's lifetime (never persisted),
//! as the C# App kept them, sized by `snip_history_count` / `snip_history_budget_mb`.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use screenpaste_core::capture::overlay_key_router::{OverlayCommand, OverlayKeyContext};
use screenpaste_core::capture::snip_record_store::{
    SnipRecord, SnipRecordStore, snip_history_budget_bytes, snip_history_capacity,
};
use screenpaste_core::capture::snip_region_history::SnipRegionHistory;
use screenpaste_core::editor::tool_kind::ToolKind;
use screenpaste_core::geom::{PixelRect, Rect};
use screenpaste_core::image::BgraImage;
use screenpaste_core::rendering::compositor::{self, CursorLayer};
use screenpaste_core::rendering::cursor_alpha::{CursorSnapshot, placement};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOW, SetForegroundWindow, SetWindowDisplayAffinity, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use super::dialogs::{self, Question};
use super::{Overlay, Phase};
use crate::app;
use crate::win::screen;

/// A held F5 refreshes about four times a second.
const REFRESH_REPEAT: Duration = Duration::from_millis(250);

/// This capture's own screen and pointer.
pub(super) struct Live {
    pub shot: Arc<BgraImage>,
    pub cursor: Option<CursorSnapshot>,
}

struct SnipContext {
    regions: SnipRegionHistory,
    records: SnipRecordStore<SnipRecord>,
    last_refresh: Option<Instant>,
}

thread_local! {
    static CONTEXT: RefCell<SnipContext> = RefCell::new(SnipContext {
        regions: SnipRegionHistory::default(),
        records: SnipRecordStore::new(0, 0),
        last_refresh: None,
    });
}

fn with<R>(f: impl FnOnce(&mut SnipContext) -> R) -> R {
    CONTEXT.with(|c| f(&mut c.borrow_mut()))
}

/// A new capture starts again from the newest area, on its own screen: a record of another
/// screen layout could not back this overlay. The store follows the settings' size.
pub(super) fn begin(screen: &PixelRect) {
    let s = app::settings();
    let capacity = snip_history_capacity(s.snip_history_count);
    let budget = snip_history_budget_bytes(s.snip_history_budget_mb);
    with(|c| {
        c.regions.reset();
        if c.records.capacity() != usize::try_from(capacity).unwrap_or(0)
            || c.records.budget_bytes() != budget
        {
            let mut resized = SnipRecordStore::new(capacity, budget);
            let old = std::mem::replace(&mut c.records, SnipRecordStore::new(0, 0));
            let kept: Vec<SnipRecord> = old.items().cloned().collect();
            for r in kept.into_iter().rev() {
                let bytes = r.bytes();
                resized.add(r, bytes);
            }
            c.records = resized;
        }
        c.records.reset();
        c.records.remove_all(|r| r.screen != *screen);
    });
}

/// The tray's "clear snip history".
pub(super) fn clear() {
    with(|c| {
        c.regions.clear();
        c.records.clear();
    });
}

/// A remembered area (screen px) in overlay-local px, kept on the virtual `screen`.
pub(super) fn fit_into(screen_rect: Rect, screen: PixelRect) -> Rect {
    SnipRegionHistory::fit_into(screen_rect, screen)
}

impl Overlay {
    /// Execute a snip-context command; false leaves the key unhandled.
    pub(super) fn run_snip_command(
        &mut self,
        command: OverlayCommand,
        ctx: &OverlayKeyContext,
    ) -> bool {
        match command {
            OverlayCommand::ToggleCursor => {
                if !ctx.is_repeat {
                    self.toggle_cursor(); // a held ` must not make it flicker
                }
            }
            OverlayCommand::PreviousRegion => {
                let r = with(|c| c.regions.older());
                self.apply_remembered_region(r);
            }
            OverlayCommand::NextRegion => {
                let r = with(|c| c.regions.newer());
                self.apply_remembered_region(r);
            }
            OverlayCommand::HistoryPrevious => self.step_snip_history(true),
            OverlayCommand::HistoryNext => self.step_snip_history(false),
            OverlayCommand::RefreshScreenshot => self.refresh_screenshot(ctx.is_repeat),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------- backdrop ---

    /// Show `shot` behind everything, with its pointer, and drop whatever was derived from
    /// the previous one (its bitmaps, the blurs).
    fn show_backdrop(&mut self, shot: Arc<BgraImage>, cursor: Option<CursorSnapshot>) {
        self.shot = shot;
        self.shot_cursor = cursor;
        self.shot_bitmap = None;
        self.cursor_bitmap = None;
        self.sampled = None;
        self.cache.clear();
        self.invalidate();
    }

    // -------------------------------------------------------------- pointer ---

    /// ` or !: show or hide the captured pointer, remembered for later captures.
    fn toggle_cursor(&mut self) {
        self.show_cursor = !self.show_cursor;
        let on = self.show_cursor;
        app::update_settings(|s| s.snip_show_cursor = on);
        self.cache.clear(); // a blur over it shows it too
    }

    /// The pointer as the compositor draws it, or `None` while it is hidden.
    pub(super) fn shown_cursor(&self) -> Option<CursorLayer> {
        let c = self.shot_cursor.as_ref().filter(|_| self.show_cursor)?;
        Some(CursorLayer {
            image: c.image.clone(),
            position: c.local_to(self.screen),
        })
    }

    // ------------------------------------------------------------ last areas ---

    /// R / Shift+R: take a remembered area. Framing, it is chosen; editing, the region moves
    /// there and the annotations stay with the content.
    fn apply_remembered_region(&mut self, remembered: Option<Rect>) {
        let Some(screen_rect) = remembered else {
            return;
        };
        let local = fit_into(screen_rect, self.screen);
        match self.phase {
            Phase::Selecting => self.accept_region(local),
            Phase::Editing => self.apply_region(local),
        }
    }

    // ---------------------------------------------------------- snip history ---

    /// , / .: show the next older or newer snip, flattened into its screenshot with its area
    /// chosen, or, past the newest, this capture's own screen to frame afresh. Annotations
    /// made since go with it, so with some on the canvas this asks first; declining stays.
    fn step_snip_history(&mut self, older: bool) {
        let moved = with(|c| {
            if older {
                c.records.move_older()
            } else {
                c.records.move_newer()
            }
        });
        if !moved {
            return;
        }
        if self.phase == Phase::Editing && self.editor.has_annotations() {
            dialogs::confirm(
                self,
                Question::History,
                |o| o.show_current_snip(),
                move |_| {
                    // A step and its opposite always undo each other.
                    with(|c| {
                        if older {
                            c.records.move_newer()
                        } else {
                            c.records.move_older()
                        }
                    });
                },
            );
            return;
        }
        self.show_current_snip();
    }

    fn show_current_snip(&mut self) {
        let record = with(|c| c.records.current().cloned());
        if self.phase == Phase::Editing {
            self.editor.select_tool(ToolKind::None);
            self.return_to_selecting();
        }
        match record {
            None => {
                let (shot, cursor) = (self.live.shot.clone(), self.live.cursor.clone());
                self.show_backdrop(shot, cursor);
            }
            Some(r) => {
                let shot = compositor::paste_region(&r.screenshot, &r.annotated, r.region);
                self.show_backdrop(Arc::new(shot), r.cursor.clone());
                self.accept_region(r.region.to_rect());
            }
        }
    }

    /// A successful output: remember its area for R and the snip for , / .. The record keeps
    /// the pointer apart from the flattened area, so a replay can show or hide it again.
    pub(super) fn record_snip(&self, output: &BgraImage) {
        let region = PixelRect::rounded(&self.selection);
        let screen_rect = region
            .to_rect()
            .offset(self.screen.x as f64, self.screen.y as f64);
        with(|c| c.regions.push(screen_rect));
        let bytes =
            SnipRecord::bytes_of(i64::from(self.shot.width()), i64::from(self.shot.height()))
                + SnipRecord::bytes_of(i64::from(output.width()), i64::from(output.height()));
        if !with(|c| c.records.accepts(bytes)) {
            return;
        }
        let cursor_in_region = self.shown_cursor().is_some_and(|c| {
            placement::in_region(
                c.position,
                c.image.width() as i32,
                c.image.height() as i32,
                region,
            )
            .is_some()
        });
        let annotated = if cursor_in_region {
            self.compose_region(None).unwrap_or_else(|| output.clone())
        } else {
            output.clone()
        };
        let record = SnipRecord {
            screenshot: self.shot.clone(),
            screen: self.screen,
            region,
            annotated: Arc::new(annotated),
            cursor: self.shot_cursor.clone(),
        };
        let bytes = record.bytes();
        with(|c| c.records.add(record, bytes));
    }

    // --------------------------------------------------------------- refresh ---

    /// F5: the screen as it is now replaces the screenshot, in either phase; the area and the
    /// annotations stay, and a replayed snip gives way to the live screen. Held, it refreshes
    /// about four times a second. The pointer stays the one from the capture's start.
    fn refresh_screenshot(&mut self, is_repeat: bool) {
        let now = Instant::now();
        let too_soon = with(|c| {
            let soon = is_repeat
                && c.last_refresh
                    .is_some_and(|t| now.duration_since(t) < REFRESH_REPEAT);
            if !soon {
                c.last_refresh = Some(now);
            }
            soon
        });
        if too_soon {
            return;
        }
        let Some(fresh) = self.capture_from_under_overlay() else {
            return;
        };
        let fresh = Arc::new(fresh);
        self.live.shot = fresh.clone();
        with(|c| c.records.reset());
        let cursor = self.live.cursor.clone();
        self.show_backdrop(fresh, cursor);
    }

    /// The screen without the overlay: excluded from screen capture for the moment (Windows
    /// 10 2004 and later), otherwise hidden while the shot is taken. `None` when the screen
    /// layout no longer matches the overlay's, or the screen could not be read.
    fn capture_from_under_overlay(&self) -> Option<BgraImage> {
        // SAFETY: changing our own window's capture affinity / visibility, restored below.
        let excluded =
            unsafe { SetWindowDisplayAffinity(self.hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok();
        if !excluded {
            // SAFETY: hiding our own window; shown again below.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        // SAFETY: waiting for the compositor to leave the overlay out of its next frame.
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
        let screen = screen::virtual_screen();
        let shot = (screen == self.screen)
            .then(|| screen::capture(screen))
            .flatten();
        // SAFETY: as above.
        unsafe {
            if excluded {
                let _ = SetWindowDisplayAffinity(self.hwnd, WDA_NONE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        shot
    }
}
