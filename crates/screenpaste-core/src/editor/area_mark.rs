//! A right-click with a fill tool (shape, blur, eraser) marks the UI element under the
//! cursor (C# `AreaMark.cs`): the deepest element of the detection chain, turned from
//! screen px into region-local px and cut to the region. Pure, so the clipping is unit
//! tested.

use crate::geom::Rect;

/// The deepest element of `chain` (screen px, smallest first, as the element detector
/// returns it) within `region`, or `None` when nothing usable is there.
///
/// The C# code picked it with `DetectionChooser.Pick(chain, DetectMode.Element, 0)`, which
/// is the chain's first entry.
pub fn element_in_region(chain: &[Rect], region: Rect, min_size: f64) -> Option<Rect> {
    chain
        .first()
        .and_then(|element| clip(*element, region, min_size))
}

/// `rect` (screen px) cut to `region` (screen px) and made relative to the region's
/// top-left. `None` when what is left is thinner than `min_size` on either side, which
/// includes not overlapping at all.
pub fn clip(rect: Rect, region: Rect, min_size: f64) -> Option<Rect> {
    let r = rect.intersect(&region);
    if r.is_empty() || r.width < min_size || r.height < min_size {
        return None;
    }
    Some(Rect::new(r.x - region.x, r.y - region.y, r.width, r.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from AreaMarkTests.cs.

    const MIN: f64 = 4.0;
    const REGION: Rect = Rect::new(100.0, 100.0, 400.0, 300.0); // on screen

    // ------------------------------------------------------------ clip ---

    #[test]
    fn clip_an_element_inside_the_region_becomes_region_local() {
        assert_eq!(
            clip(Rect::new(150.0, 120.0, 50.0, 40.0), REGION, MIN),
            Some(Rect::new(50.0, 20.0, 50.0, 40.0))
        );
    }

    #[test]
    fn clip_an_element_running_past_the_region_is_cut_at_its_edge() {
        assert_eq!(
            clip(Rect::new(450.0, 350.0, 100.0, 100.0), REGION, MIN),
            Some(Rect::new(350.0, 250.0, 50.0, 50.0))
        );
    }

    #[test]
    fn clip_an_element_covering_the_region_is_the_whole_region() {
        assert_eq!(
            clip(Rect::new(0.0, 0.0, 1920.0, 1080.0), REGION, MIN),
            Some(Rect::new(0.0, 0.0, 400.0, 300.0))
        );
    }

    #[test]
    fn clip_an_element_outside_the_region_is_nothing() {
        assert_eq!(clip(Rect::new(600.0, 450.0, 50.0, 50.0), REGION, MIN), None);
    }

    #[test]
    fn clip_an_element_that_only_touches_the_region_is_nothing() {
        assert_eq!(clip(Rect::new(500.0, 150.0, 60.0, 60.0), REGION, MIN), None);
    }

    #[test]
    fn clip_a_sliver_at_least_the_minimum_is_kept() {
        // 5 px of it lie inside the region.
        assert_eq!(
            clip(Rect::new(495.0, 150.0, 30.0, 60.0), REGION, MIN),
            Some(Rect::new(395.0, 50.0, 5.0, 60.0))
        );
    }

    #[test]
    fn clip_a_sliver_thinner_than_the_minimum_is_nothing() {
        for (x, y, w, h) in [
            (498.0, 150.0, 30.0, 60.0), // 2 px of it inside
            (200.0, 200.0, 3.0, 80.0),  // thinner than the minimum to begin with
        ] {
            assert_eq!(clip(Rect::new(x, y, w, h), REGION, MIN), None, "({x}, {y})");
        }
    }

    // ------------------------------------------------------------ element_in_region ---

    const BUTTON: Rect = Rect::new(110.0, 110.0, 40.0, 20.0);
    const PANEL: Rect = Rect::new(100.0, 100.0, 300.0, 200.0);
    const WINDOW: Rect = Rect::new(50.0, 50.0, 800.0, 600.0);

    #[test]
    fn element_in_region_marks_the_deepest_element() {
        let chain = [BUTTON, PANEL, WINDOW];

        assert_eq!(
            element_in_region(&chain, REGION, MIN),
            Some(Rect::new(10.0, 10.0, 40.0, 20.0))
        );
    }

    #[test]
    fn element_in_region_with_only_the_window_detected_marks_the_windows_part_of_the_region() {
        assert_eq!(
            element_in_region(&[WINDOW], REGION, MIN),
            Some(Rect::new(0.0, 0.0, 400.0, 300.0))
        );
    }

    #[test]
    fn element_in_region_with_nothing_detected_is_nothing() {
        assert_eq!(element_in_region(&[], REGION, MIN), None);
    }
}
