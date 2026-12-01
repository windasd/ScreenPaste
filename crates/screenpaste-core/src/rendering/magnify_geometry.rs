//! The pure geometry of a magnifier ("局部放大") annotation (from C# `MagnifyEffects.cs`):
//! the zoom range, the enlarged view's size and its auto-placement next to the framed
//! source, the frame and connector drawn around the source, the border inset in the view,
//! and keeping the view centred when its size changes. All in region-local px; the
//! renderer draws what these describe, and the pixels come from [`sample_area`].
//!
//! The C# host Canvas was sized to the enlarged view, so hit-testing and the selection box
//! covered only that; the frame and connector are decoration that hangs outside it.

use crate::editor::annotation::MagnifySpec;
use crate::editor::color_format::round_half_even;
use crate::editor::handle_geometry::clamp;
use crate::editor::tool_kind::ShapeKind;
use crate::geom::{PixelRect, Point, Rect, Size};

pub const MIN_ZOOM: f64 = 1.2;
pub const MAX_ZOOM: f64 = 10.0;

/// Default distance of an auto-placed view from the framed source.
const GAP: f64 = 16.0;
/// The enlarged view never collapses below this on a side, so it stays visible.
const MIN_VIEW_SIDE: f64 = 8.0;
/// A rounded magnifier's corners: a sixth of the shorter side, at most this.
const MAX_CORNER_RADIUS: f64 = 14.0;
/// Two zooms closer than this are the same zoom.
const ZOOM_EPSILON: f64 = 0.001;

/// The enlarged view's size: the framed source scaled by the zoom, rounded to whole px and
/// never below a visible minimum.
pub fn view_size(spec: &MagnifySpec) -> Size {
    Size::new(
        MIN_VIEW_SIDE.max(round_half_even(spec.source.width * spec.zoom)),
        MIN_VIEW_SIDE.max(round_half_even(spec.source.height * spec.zoom)),
    )
}

/// The enlarged view at `view_origin`.
pub fn view_rect(view_origin: Point, spec: &MagnifySpec) -> Rect {
    Rect::from_origin_size(view_origin, view_size(spec))
}

/// Where a new magnifier's enlarged view goes: the first side of the framed source with room
/// for it inside `selection` (right, below, left, above), else clamped next to it.
pub fn place(spec: &MagnifySpec, selection: Rect) -> Point {
    let s = spec.source;
    let size = view_size(spec);
    let (w, h) = (size.width, size.height);

    let candidates = [
        Point::new(s.right() + GAP, s.y + s.height / 2.0 - h / 2.0),
        Point::new(s.x + s.width / 2.0 - w / 2.0, s.bottom() + GAP),
        Point::new(s.x - GAP - w, s.y + s.height / 2.0 - h / 2.0),
        Point::new(s.x + s.width / 2.0 - w / 2.0, s.y - GAP - h),
    ];

    let fits = |p: &Point| {
        p.x >= selection.x
            && p.y >= selection.y
            && p.x + w <= selection.right()
            && p.y + h <= selection.bottom()
    };
    candidates.iter().copied().find(fits).unwrap_or_else(|| {
        let first = candidates[0];
        Point::new(
            clamp(first.x, selection.x, selection.x.max(selection.right() - w)),
            clamp(
                first.y,
                selection.y,
                selection.y.max(selection.bottom() - h),
            ),
        )
    })
}

/// Where the segment from the centre of `r` towards `toward` leaves its outline.
pub fn edge_point(r: Rect, shape: ShapeKind, toward: Point) -> Point {
    let c = r.center();
    let (dx, dy) = (toward.x - c.x, toward.y - c.y);
    let (a, b) = (r.width / 2.0, r.height / 2.0);
    if a <= 0.0 || b <= 0.0 || (dx.abs() < 1e-6 && dy.abs() < 1e-6) {
        return c;
    }

    if shape == ShapeKind::Ellipse {
        let d = (dx * dx / (a * a) + dy * dy / (b * b)).sqrt();
        return Point::new(c.x + dx / d, c.y + dy / d);
    }

    let tx = if dx.abs() < 1e-6 {
        f64::INFINITY
    } else {
        a / dx.abs()
    };
    let ty = if dy.abs() < 1e-6 {
        f64::INFINITY
    } else {
        b / dy.abs()
    };
    let t = tx.min(ty);
    Point::new(c.x + dx * t, c.y + dy * t)
}

/// The corner radius of a rounded magnifier of `size` — its view, its clip and its framed
/// source alike.
pub fn corner_radius(size: Size) -> f64 {
    MAX_CORNER_RADIUS.min(size.width.min(size.height) / 6.0)
}

/// The pixels the view enlarges: the framed source rounded to whole pixels, at least one on
/// each side.
pub fn sample_area(spec: &MagnifySpec) -> PixelRect {
    let px = |v: f64| round_half_even(v) as i32;
    PixelRect::new(
        px(spec.source.x),
        px(spec.source.y),
        px(spec.source.width).max(1),
        px(spec.source.height).max(1),
    )
}

/// What is drawn around the framed source, under the enlarged view, in the border colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decoration {
    /// The framed source, outlined in the magnifier's shape (rounded by
    /// [`corner_radius`] of its own size).
    pub source: Rect,
    /// From the source's outline to the view's, towards each other's centre; `None` when
    /// the magnifier has no connector or the view already covers its own source.
    pub connector: Option<(Point, Point)>,
    /// The stroke width of the frame and the connector.
    pub thickness: f64,
}

/// The frame and connector of a magnifier whose view is at `view_origin`; rebuilt whenever
/// the view moves, since the framed source stays pinned to the content.
pub fn decoration(spec: &MagnifySpec, view_origin: Point) -> Decoration {
    let src = spec.source;
    let view = view_rect(view_origin, spec);
    // A connector is noise when the enlarged view already covers its own source.
    let connector = (spec.connector && !src.intersects_with(&view)).then(|| {
        (
            edge_point(src, spec.shape, view.center()),
            edge_point(view, spec.shape, src.center()),
        )
    });
    Decoration {
        source: src,
        connector,
        thickness: (spec.border_thickness * 0.6).max(1.0),
    }
}

/// The border drawn on top of the enlarged view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// Inset by half the stroke so the border sits fully inside the view.
    pub frame: Rect,
    pub thickness: f64,
    /// For a rounded magnifier ([`corner_radius`] of the view), else 0.
    pub corner_radius: f64,
}

/// The border of a magnifier whose view is at `view_origin`, or `None` when it has none.
pub fn outline(spec: &MagnifySpec, view_origin: Point) -> Option<Outline> {
    let t = spec.border_thickness.max(0.0);
    if t <= 0.0 {
        return None;
    }
    let size = view_size(spec);
    Some(Outline {
        frame: Rect::new(
            view_origin.x + t / 2.0,
            view_origin.y + t / 2.0,
            (size.width - t).max(0.0),
            (size.height - t).max(0.0),
        ),
        thickness: t,
        corner_radius: if spec.shape == ShapeKind::RoundedRectangle {
            corner_radius(size)
        } else {
            0.0
        },
    })
}

/// Where the view goes when the magnifier changes from `before` to `after` (another zoom,
/// source size or look): kept centred where it is, so it does not walk away from the spot
/// the user put it in. Reversible: going back re-centres about the same point.
pub fn reframe(view_origin: Point, before: &MagnifySpec, after: &MagnifySpec) -> Point {
    let size_before = view_size(before);
    let size_after = view_size(after);
    Point::new(
        view_origin.x - (size_after.width - size_before.width) / 2.0,
        view_origin.y - (size_after.height - size_before.height) / 2.0,
    )
}

/// The magnifier at another zoom (held to [`MIN_ZOOM`]..=[`MAX_ZOOM`]), its view growing or
/// shrinking about its centre: the new view origin and spec, or `None` when it already is
/// at that zoom.
pub fn zoomed(view_origin: Point, spec: &MagnifySpec, zoom: f64) -> Option<(Point, MagnifySpec)> {
    let zoom = clamp(zoom, MIN_ZOOM, MAX_ZOOM);
    if (zoom - spec.zoom).abs() < ZOOM_EPSILON {
        return None;
    }
    let next = MagnifySpec { zoom, ..*spec };
    Some((reframe(view_origin, spec, &next), next))
}

/// The view nudged back inside `bounds` when it still fits, so growing the framed source
/// (or zooming in) does not shove it off the capture. A view too big to fit is left alone —
/// there is nowhere better to put it.
pub fn clamp_view_into(view_origin: Point, spec: &MagnifySpec, bounds: Rect) -> Point {
    let size = view_size(spec);
    if size.width > bounds.width || size.height > bounds.height {
        return view_origin;
    }
    Point::new(
        clamp(view_origin.x, bounds.x, bounds.right() - size.width),
        clamp(view_origin.y, bounds.y, bounds.bottom() - size.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    // Ported from MagnifyEffectsTests.cs, plus the decoration and reframing it drew.

    fn spec(source: Rect, zoom: f64, shape: ShapeKind) -> MagnifySpec {
        MagnifySpec {
            source,
            shape,
            zoom,
            border_thickness: 3.0,
            border_color: Color::from_rgb(255, 0, 0),
            connector: true,
            shadow: true,
            smooth: true,
            include_annotations: true,
        }
    }

    fn rounded(source: Rect, zoom: f64) -> MagnifySpec {
        spec(source, zoom, ShapeKind::RoundedRectangle)
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 5e-7, "{actual} != {expected}");
    }

    #[test]
    fn view_size_is_the_framed_source_scaled_by_zoom() {
        for (w, h, zoom, expected_w, expected_h) in [
            (100.0, 50.0, 2.5, 250.0, 125.0),
            (70.0, 34.0, 3.0, 210.0, 102.0),
            (40.0, 24.0, 10.0, 400.0, 240.0),
        ] {
            let size = view_size(&rounded(Rect::new(0.0, 0.0, w, h), zoom));

            assert_eq!(size, Size::new(expected_w, expected_h), "{w}x{h} at {zoom}");
        }
    }

    #[test]
    fn view_size_never_collapses_below_a_visible_minimum() {
        let size = view_size(&rounded(Rect::new(0.0, 0.0, 1.0, 1.0), 1.2));

        assert!(size.width >= 8.0);
        assert!(size.height >= 8.0);
    }

    #[test]
    fn place_puts_the_enlarged_view_beside_the_source_inside_the_selection() {
        let selection = Rect::new(0.0, 0.0, 420.0, 300.0);
        let spec = rounded(Rect::new(40.0, 60.0, 70.0, 34.0), 2.5);

        let at = place(&spec, selection);
        let size = view_size(&spec);

        assert!(at.x >= selection.x);
        assert!(at.y >= selection.y);
        assert!(at.x + size.width <= selection.right());
        assert!(at.y + size.height <= selection.bottom());
        assert!(
            at.x >= spec.source.right(),
            "prefers the space to the right of the source"
        );
    }

    #[test]
    fn place_falls_back_to_a_clamped_position_when_the_view_cannot_fit_beside_the_source() {
        let selection = Rect::new(0.0, 0.0, 200.0, 200.0);
        // View far larger than the selection.
        let spec = rounded(Rect::new(10.0, 10.0, 180.0, 180.0), 10.0);

        let at = place(&spec, selection);

        assert_eq!(at, Point::new(selection.x, selection.y));
    }

    #[test]
    fn edge_point_lands_on_the_rect_border_towards_the_target() {
        for shape in [ShapeKind::Rectangle, ShapeKind::RoundedRectangle] {
            let r = Rect::new(0.0, 0.0, 100.0, 50.0);

            let p = edge_point(r, shape, Point::new(500.0, 25.0));

            assert_close(p.x, r.right()); // straight to the right -> exits the east edge
            assert_close(p.y, 25.0);
        }
    }

    #[test]
    fn edge_point_lands_on_the_ellipse_border() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0); // radii 50 x 25, centred at (50,25)

        let p = edge_point(r, ShapeKind::Ellipse, Point::new(50.0, 500.0));

        assert_close(p.x, 50.0); // straight down -> bottom of the ellipse
        assert_close(p.y, r.bottom());
    }

    #[test]
    fn edge_point_returns_the_centre_when_the_target_is_the_centre() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);

        let p = edge_point(r, ShapeKind::Rectangle, Point::new(50.0, 25.0));

        assert_eq!(p, Point::new(50.0, 25.0));
    }

    #[test]
    fn decoration_connects_the_source_to_a_view_beside_it() {
        let spec = spec(Rect::new(0.0, 0.0, 20.0, 20.0), 2.0, ShapeKind::Rectangle);

        let d = decoration(&spec, Point::new(100.0, -10.0)); // view 40x40, centred at y = 10

        assert_eq!(d.source, spec.source);
        assert_close(d.thickness, 1.8);
        let (from, to) = d.connector.expect("a connector");
        assert_close(from.x, 20.0);
        assert_close(from.y, 10.0);
        assert_close(to.x, 100.0);
        assert_close(to.y, 10.0);
    }

    #[test]
    fn decoration_has_no_connector_over_its_own_source_or_when_turned_off() {
        let over = spec(Rect::new(0.0, 0.0, 20.0, 20.0), 2.0, ShapeKind::Rectangle);
        assert_eq!(decoration(&over, Point::new(-10.0, -10.0)).connector, None);

        let off = MagnifySpec {
            connector: false,
            ..over
        };
        assert_eq!(decoration(&off, Point::new(100.0, 0.0)).connector, None);
    }

    #[test]
    fn outline_sits_inside_the_view() {
        let spec = rounded(Rect::new(0.0, 0.0, 40.0, 30.0), 2.0); // view 80x60

        let o = outline(&spec, Point::new(10.0, 20.0)).expect("a border");

        assert_eq!(o.frame, Rect::new(11.5, 21.5, 77.0, 57.0));
        assert_eq!(o.corner_radius, 10.0);
        let none = MagnifySpec {
            border_thickness: 0.0,
            ..spec
        };
        assert_eq!(outline(&none, Point::ORIGIN), None);
    }

    #[test]
    fn zoomed_keeps_the_view_centred_and_holds_the_range() {
        let spec = rounded(Rect::new(0.0, 0.0, 20.0, 20.0), 2.0); // view 40x40
        let origin = Point::new(100.0, 100.0);

        let (at, next) = zoomed(origin, &spec, 4.0).expect("a new zoom");
        assert_eq!(next.zoom, 4.0);
        assert_eq!(at, Point::new(80.0, 80.0)); // 80x80, still centred on (120, 120)
        assert_eq!(reframe(at, &next, &spec), origin);

        assert_eq!(
            zoomed(origin, &spec, 50.0).map(|(_, s)| s.zoom),
            Some(MAX_ZOOM)
        );
        assert_eq!(zoomed(origin, &spec, 2.0), None);
    }

    #[test]
    fn clamp_view_into_nudges_a_view_that_fits_and_leaves_one_that_does_not() {
        let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
        let small = rounded(Rect::new(0.0, 0.0, 20.0, 20.0), 2.0); // 40x40
        assert_eq!(
            clamp_view_into(Point::new(380.0, -5.0), &small, bounds),
            Point::new(360.0, 0.0)
        );

        let huge = rounded(Rect::new(0.0, 0.0, 300.0, 300.0), 2.0);
        let at = Point::new(50.0, 50.0);
        assert_eq!(clamp_view_into(at, &huge, bounds), at);
    }

    #[test]
    fn sample_area_rounds_the_source_to_whole_pixels() {
        let spec = rounded(Rect::new(10.4, 9.6, 0.2, 20.5), 2.0);

        assert_eq!(sample_area(&spec), PixelRect::new(10, 10, 1, 20));
    }
}
