//! Port of `src/ScreenPaste/Output/PrintService.cs` (the `PrintLayout` geometry only; the
//! print dialog and the job stay in the Windows app).
//!
//! Where a capture goes on the printed page. Units are WPF's 1/96 inch, so one capture pixel
//! printed at 100% is one unit. Pure, so it is unit tested; the print service uses it.

use crate::geom::{Point, Rect, Size};

/// Rounding slack when checking a driver-reported area against the page.
const SLACK: f64 = 0.5;

/// The capture's rectangle on the page: shrunk to fit `printable_area` with its aspect ratio
/// kept, never enlarged past 100%, and centred. An empty capture or area places nothing (a
/// zero-size rect).
pub fn fit_to_page(image: Size, printable_area: Rect) -> Rect {
    let centre = Point::new(
        printable_area.x + printable_area.width / 2.0,
        printable_area.y + printable_area.height / 2.0,
    );
    if image.width <= 0.0
        || image.height <= 0.0
        || printable_area.width <= 0.0
        || printable_area.height <= 0.0
    {
        return Rect::from_origin_size(centre, Size::new(0.0, 0.0));
    }

    let scale =
        1f64.min((printable_area.width / image.width).min(printable_area.height / image.height));
    let (w, h) = (image.width * scale, image.height * scale);
    Rect::new(centre.x - w / 2.0, centre.y - h / 2.0, w, h)
}

/// The page orientation the print dialog starts with: landscape for a capture wider than it
/// is tall.
pub fn is_landscape(image: Size) -> bool {
    image.width > image.height
}

/// The printable area to lay out in. Some drivers keep reporting the portrait area after the
/// page has been turned landscape (or the other way round), which would cut the capture off;
/// an area that only fits the page turned is turned to match. With nothing usable reported,
/// the whole page.
pub fn imageable(page: Size, reported: Rect) -> Rect {
    let whole = Rect::from_origin_size(Point::ORIGIN, page);
    if reported.is_empty() || reported.width <= 0.0 || reported.height <= 0.0 {
        return whole;
    }
    if page.width <= 0.0 || page.height <= 0.0 || fits(&reported, page) {
        return reported;
    }

    let turned = Rect::new(reported.y, reported.x, reported.height, reported.width);
    if fits(&turned, page) { turned } else { whole }
}

fn fits(area: &Rect, page: Size) -> bool {
    area.x >= -SLACK
        && area.y >= -SLACK
        && area.right() <= page.width + SLACK
        && area.bottom() <= page.height + SLACK
}

#[cfg(test)]
mod tests {
    //! Placing a capture on the printed page (Ctrl+P). Units are WPF's 1/96 inch, so a pixel
    //! printed at 100% is one unit: a capture is shrunk to fit the printable area, keeping its
    //! aspect ratio, never enlarged past 100%, and centred.

    use super::*;

    const TOLERANCE: f64 = 1e-9;
    const A4_PORTRAIT: Rect = Rect::new(0.0, 0.0, 793.7, 1122.5);

    fn assert_rect(expected: Rect, actual: Rect) {
        let close = |a: f64, b: f64| (a - b).abs() <= TOLERANCE;
        assert!(
            close(expected.x, actual.x)
                && close(expected.y, actual.y)
                && close(expected.width, actual.width)
                && close(expected.height, actual.height),
            "expected {expected:?}, got {actual:?}"
        );
    }

    fn page_of(size: Size) -> Rect {
        Rect::from_origin_size(Point::ORIGIN, size)
    }

    // ---------------------------------------------------------------- fit ---

    #[test]
    fn fit_to_page_shrinks_a_landscape_capture_to_the_area_width_centred_vertically() {
        let area = Rect::new(0.0, 0.0, 800.0, 1100.0);

        let placed = fit_to_page(Size::new(2000.0, 1000.0), area);

        assert_rect(Rect::new(0.0, 350.0, 800.0, 400.0), placed);
    }

    #[test]
    fn fit_to_page_shrinks_a_portrait_capture_to_the_area_height_centred_horizontally() {
        let area = Rect::new(0.0, 0.0, 800.0, 1100.0);

        let placed = fit_to_page(Size::new(1000.0, 2200.0), area);

        assert_rect(Rect::new(150.0, 0.0, 500.0, 1100.0), placed);
    }

    #[test]
    fn fit_to_page_on_a_landscape_page_uses_the_wider_side() {
        let landscape = Rect::new(0.0, 0.0, 1100.0, 800.0);

        let placed = fit_to_page(Size::new(2200.0, 1000.0), landscape);

        assert_rect(Rect::new(0.0, 150.0, 1100.0, 500.0), placed);
    }

    #[test]
    fn fit_to_page_never_enlarges_a_small_capture_past_one_hundred_percent() {
        let area = Rect::new(0.0, 0.0, 800.0, 1100.0);

        let placed = fit_to_page(Size::new(200.0, 100.0), area);

        assert_rect(Rect::new(300.0, 500.0, 200.0, 100.0), placed);
    }

    #[test]
    fn fit_to_page_centres_within_an_inset_printable_area() {
        // The printer's margins: the printable area does not start at the page corner.
        let area = Rect::new(48.0, 36.0, 700.0, 1000.0);

        let placed = fit_to_page(Size::new(100.0, 100.0), area);

        assert_rect(Rect::new(348.0, 486.0, 100.0, 100.0), placed);
    }

    #[test]
    fn fit_to_page_keeps_the_aspect_ratio_and_stays_inside_the_area() {
        let image = Size::new(1919.0, 1081.0);

        let placed = fit_to_page(image, A4_PORTRAIT);

        assert!(
            (image.width / image.height - placed.width / placed.height).abs() <= 1e-6,
            "{placed:?}"
        );
        assert!(A4_PORTRAIT.contains_rect(&placed), "{placed:?}");
    }

    #[test]
    fn fit_to_page_a_capture_that_exactly_fits_prints_at_one_hundred_percent() {
        let area = Rect::new(10.0, 20.0, 640.0, 480.0);

        let placed = fit_to_page(Size::new(640.0, 480.0), area);

        assert_rect(area, placed);
    }

    #[test]
    fn fit_to_page_an_empty_capture_places_nothing() {
        for (width, height) in [(0.0, 100.0), (100.0, 0.0)] {
            let placed = fit_to_page(Size::new(width, height), Rect::new(0.0, 0.0, 800.0, 1100.0));

            assert_eq!(0.0, placed.width);
            assert_eq!(0.0, placed.height);
        }
    }

    #[test]
    fn fit_to_page_an_empty_printable_area_places_nothing() {
        let placed = fit_to_page(Size::new(640.0, 480.0), Rect::new(5.0, 5.0, 0.0, 0.0));

        assert_eq!(0.0, placed.width);
        assert_eq!(0.0, placed.height);
    }

    // ---------------------------------------------------------------- orientation ---

    #[test]
    fn is_landscape_only_for_captures_wider_than_tall() {
        for (width, height, expected) in [
            (1920.0, 1080.0, true),
            (1080.0, 1920.0, false),
            (500.0, 500.0, false),
        ] {
            assert_eq!(expected, is_landscape(Size::new(width, height)));
        }
    }

    // ---------------------------------------------------------------- imageable area ---

    #[test]
    fn imageable_keeps_a_reported_area_that_lies_on_the_page() {
        let reported = Rect::new(18.0, 18.0, 757.0, 1086.0);

        assert_eq!(reported, imageable(A4_PORTRAIT.size(), reported));
    }

    #[test]
    fn imageable_turns_an_area_reported_for_the_other_orientation() {
        // Some drivers report the portrait area even after the page was turned landscape.
        let landscape = Size::new(1122.5, 793.7);

        let area = imageable(landscape, Rect::new(18.0, 24.0, 757.0, 1080.0));

        assert_rect(Rect::new(24.0, 18.0, 1080.0, 757.0), area);
    }

    #[test]
    fn imageable_falls_back_to_the_whole_page_when_the_area_fits_neither_way() {
        let area = imageable(A4_PORTRAIT.size(), Rect::new(0.0, 0.0, 2000.0, 2000.0));

        assert_eq!(page_of(A4_PORTRAIT.size()), area);
    }

    #[test]
    fn imageable_falls_back_to_the_whole_page_when_nothing_usable_was_reported() {
        let area = imageable(A4_PORTRAIT.size(), Rect::new(0.0, 0.0, 0.0, 0.0));

        assert_eq!(page_of(A4_PORTRAIT.size()), area);
    }

    #[test]
    fn imageable_trusts_the_reported_area_when_the_page_size_is_unknown() {
        let reported = Rect::new(18.0, 18.0, 757.0, 1086.0);

        assert_eq!(reported, imageable(Size::new(0.0, 0.0), reported));
    }
}
