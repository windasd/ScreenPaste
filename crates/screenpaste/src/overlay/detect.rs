//! UI-element detection for the selection phase (C# `ElementDetector.cs`), built on UI
//! Automation. Because the capture freezes the screen, the UIA trees of the visible windows
//! are walked once on a background thread right after the overlay opens; hovering then
//! hit-tests the cached rectangles locally with zero latency, so the overlay never waits on
//! another process. Until a window's scan finishes (or if its provider fails, e.g. elevated
//! windows), detection falls back to the whole window. Closing the overlay cancels the scan.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use screenpaste_core::geom::Rect;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_None, CUIAutomation, IUIAutomation, TreeScope_Descendants,
    UIA_BoundingRectanglePropertyId,
};

use crate::win::screen::DetectedWindow;

/// Huge trees (browsers) get truncated.
const MAX_ELEMENTS_PER_WINDOW: i32 = 3000;
/// Physical px; specks are skipped.
const MIN_ELEMENT_SIZE: f64 = 8.0;
/// How long the scan may run in all.
const SCAN_BUDGET: Duration = Duration::from_secs(5);
/// Nesting levels closer than this on every edge are one (borders, padding wrappers).
const NEAR: f64 = 3.0;

type Cache = HashMap<isize, Vec<Rect>>;

/// The element rectangles of the visible windows (screen px), filled in the background.
pub(super) struct ElementDetector {
    cache: Arc<Mutex<Cache>>,
    cancelled: Arc<AtomicBool>,
}

impl ElementDetector {
    /// Walk the UIA tree of each window (topmost first) on a background thread.
    pub fn start(windows: &[DetectedWindow]) -> ElementDetector {
        let detector = ElementDetector {
            cache: Arc::new(Mutex::new(HashMap::new())),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let snapshot: Vec<(isize, Rect)> = windows
            .iter()
            .map(|w| (w.hwnd, w.bounds.to_rect()))
            .collect();
        let (cache, cancelled) = (detector.cache.clone(), detector.cancelled.clone());
        let spawned = std::thread::Builder::new()
            .name("uia-scan".to_owned())
            .spawn(move || scan_all(&snapshot, &cache, &cancelled));
        if let Err(e) = spawned {
            crate::app::log_error(&format!("element detection did not start: {e}"));
        }
        detector
    }

    /// Stop scanning (the overlay closed).
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Candidate rectangles under a screen point for window `hwnd` (whose bounds are
    /// `window`, screen px), smallest first, always ending with the window itself.
    pub fn candidates_at(&self, hwnd: isize, window: Rect, sx: i32, sy: i32) -> Vec<Rect> {
        let cached = self
            .cache
            .lock()
            .ok()
            .and_then(|c| c.get(&hwnd).cloned())
            .unwrap_or_default();
        candidates(&cached, window, f64::from(sx), f64::from(sy))
    }
}

/// The rectangles of `rects` containing (`x`, `y`), smallest first with near-identical
/// nesting levels collapsed, ending with `window`.
pub(super) fn candidates(rects: &[Rect], window: Rect, x: f64, y: f64) -> Vec<Rect> {
    let mut result: Vec<Rect> = rects
        .iter()
        .copied()
        .filter(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        .collect();
    result.sort_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)));
    result.dedup_by(|later, earlier| nearly_equal(*later, *earlier));
    if result
        .last()
        .is_none_or(|last| !nearly_equal(*last, window))
    {
        result.push(window);
    }
    result
}

fn nearly_equal(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < NEAR
        && (a.y - b.y).abs() < NEAR
        && (a.right() - b.right()).abs() < NEAR
        && (a.bottom() - b.bottom()).abs() < NEAR
}

fn scan_all(windows: &[(isize, Rect)], cache: &Mutex<Cache>, cancelled: &AtomicBool) {
    // SAFETY: COM for this worker thread, uninitialised before it ends.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    // SAFETY: creating the UIA client object on this COM thread.
    let automation: Option<IUIAutomation> =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
    if let Some(automation) = automation {
        let started = Instant::now();
        for &(hwnd, bounds) in windows {
            if cancelled.load(Ordering::Relaxed) || started.elapsed() > SCAN_BUDGET {
                break;
            }
            let rects = scan_window(&automation, hwnd, bounds, cancelled).unwrap_or_default();
            if let Ok(mut c) = cache.lock() {
                c.insert(hwnd, rects);
            }
        }
    }
    // SAFETY: pairs with CoInitializeEx above; every COM object here is dropped by now.
    unsafe { CoUninitialize() };
}

/// The element rectangles of one window, cut to it. Elevated windows (UIPI) or broken UIA
/// providers fail: the window-level fallback then applies.
fn scan_window(
    automation: &IUIAutomation,
    hwnd: isize,
    window: Rect,
    cancelled: &AtomicBool,
) -> windows::core::Result<Vec<Rect>> {
    let mut list = Vec::new();
    // SAFETY: UIA calls on objects created here; bounding rectangles come from the cache.
    unsafe {
        let root = automation.ElementFromHandle(HWND(hwnd as _))?;
        // Bulk-fetch the bounding rectangles in one cross-process request; None mode returns
        // lightweight cached stubs, which is all the hit test needs.
        let request = automation.CreateCacheRequest()?;
        request.AddProperty(UIA_BoundingRectanglePropertyId)?;
        request.SetAutomationElementMode(AutomationElementMode_None)?;
        let condition = automation.ControlViewCondition()?;
        let found = root.FindAllBuildCache(TreeScope_Descendants, &condition, &request)?;
        let count = found.Length()?.min(MAX_ELEMENTS_PER_WINDOW);
        for i in 0..count {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let Ok(r) = found
                .GetElement(i)
                .and_then(|e| e.CachedBoundingRectangle())
            else {
                continue;
            };
            let r = Rect::new(
                f64::from(r.left),
                f64::from(r.top),
                f64::from(r.right - r.left),
                f64::from(r.bottom - r.top),
            );
            let r = r.intersect(&window);
            if !r.is_empty() && r.width >= MIN_ELEMENT_SIZE && r.height >= MIN_ELEMENT_SIZE {
                list.push(r);
            }
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);

    #[test]
    fn candidates_are_smallest_first_and_end_with_the_window() {
        let rects = [
            Rect::new(10.0, 10.0, 300.0, 200.0),
            Rect::new(20.0, 20.0, 40.0, 20.0),
            Rect::new(500.0, 500.0, 10.0, 10.0),
        ];
        let c = candidates(&rects, WINDOW, 25.0, 25.0);
        assert_eq!(c, vec![rects[1], rects[0], WINDOW]);
    }

    #[test]
    fn near_identical_levels_collapse() {
        let rects = [
            Rect::new(10.0, 10.0, 100.0, 100.0),
            Rect::new(11.0, 11.0, 99.0, 99.0),
            Rect::new(1.0, 1.0, 798.0, 598.0),
        ];
        let c = candidates(&rects, WINDOW, 50.0, 50.0);
        assert_eq!(c.len(), 2);
        assert_eq!(c[1], Rect::new(1.0, 1.0, 798.0, 598.0));
    }

    #[test]
    fn with_nothing_cached_the_window_is_the_only_candidate() {
        assert_eq!(candidates(&[], WINDOW, 5.0, 5.0), vec![WINDOW]);
    }
}
