//! Port of `src/ScreenPaste/Output/PinTransformState.cs`, and of the pure part of
//! `src/ScreenPaste/Output/PinRenderer.cs` (the image a pin copies, saves and prints:
//! [`PinTransformState::render`]).

use std::sync::Arc;

use crate::geom::Matrix;
use crate::image::BgraImage;
use crate::rendering::pixel_effects;

/// Tolerance for "on the opacity grid" and "at 100%" after floating-point steps.
const EPSILON: f64 = 1e-9;

/// How a pin shows its image (Snipaste's pin keys): zoom, a quarter-turn rotation, flips,
/// opacity, grayscale and invert, plus what a middle-click reset replaced so the next one
/// brings it back. Immutable: every change returns a new state, so PinWindow can compare the
/// old and the new one to decide what to move. Pure, so it is unit tested.
///
/// Rotation and flips act on what is on screen: a flip mirrors the pin as it is shown, after
/// its rotation, and a turn turns the pin as it is shown, mirrored or not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinTransformState {
    zoom: f64,
    rotation: i32,
    flip_horizontal: bool,
    flip_vertical: bool,
    opacity: f64,
    grayscale: bool,
    invert: bool,
    before_reset: Option<(f64, f64)>,
}

impl Default for PinTransformState {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl PinTransformState {
    pub const MIN_ZOOM: f64 = 0.1;
    pub const MAX_ZOOM: f64 = 8.0;
    pub const MIN_OPACITY: f64 = 0.1;
    pub const MAX_OPACITY: f64 = 1.0;
    /// One Ctrl+wheel notch or Ctrl++ / Ctrl+- press.
    pub const OPACITY_STEP: f64 = 0.1;

    pub const IDENTITY: PinTransformState = PinTransformState {
        zoom: 1.0,
        rotation: 0,
        flip_horizontal: false,
        flip_vertical: false,
        opacity: 1.0,
        grayscale: false,
        invert: false,
        before_reset: None,
    };

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Clockwise degrees on screen: 0, 90, 180 or 270.
    pub fn rotation(&self) -> i32 {
        self.rotation
    }

    /// Mirrored left to right, after the rotation.
    pub fn flip_horizontal(&self) -> bool {
        self.flip_horizontal
    }

    /// Mirrored top to bottom, after the rotation.
    pub fn flip_vertical(&self) -> bool {
        self.flip_vertical
    }

    pub fn opacity(&self) -> f64 {
        self.opacity
    }

    pub fn grayscale(&self) -> bool {
        self.grayscale
    }

    pub fn invert(&self) -> bool {
        self.invert
    }

    /// The zoom and opacity the last reset replaced, which the next one restores; `None`
    /// once either changes again.
    pub fn before_reset(&self) -> Option<(f64, f64)> {
        self.before_reset
    }

    /// Turned a quarter, so the pin is as wide as the image is tall.
    pub fn quarter_turned(&self) -> bool {
        matches!(self.rotation, 90 | 270)
    }

    /// Exactly one flip: the pin shows the image's mirror picture.
    pub fn is_mirrored(&self) -> bool {
        self.flip_horizontal != self.flip_vertical
    }

    /// At 100% size and fully opaque.
    pub fn is_at_rest(&self) -> bool {
        (self.zoom - 1.0).abs() < EPSILON && (self.opacity - 1.0).abs() < EPSILON
    }

    /// The rotation, then the flips, as a screen matrix (y down; WPF's row vectors, so
    /// "first A, then B" is A * B), with exact 0 and ±1 entries for the bitmap orientation
    /// and the pin's layout transform. No translation.
    pub fn orientation(&self) -> Matrix {
        let (m11, m12, m21, m22) = match self.rotation {
            90 => (0.0, 1.0, -1.0, 0.0),
            180 => (-1.0, 0.0, 0.0, -1.0),
            270 => (0.0, -1.0, 1.0, 0.0),
            _ => (1.0, 0.0, 0.0, 1.0),
        };
        // Flipping a result axis negates that output column.
        let sx = if self.flip_horizontal { -1.0 } else { 1.0 };
        let sy = if self.flip_vertical { -1.0 } else { 1.0 };
        Matrix::new(m11 * sx, m12 * sy, m21 * sx, m22 * sy, 0.0, 0.0)
    }

    /// 1: turn what is shown a quarter clockwise. Mirrored, the image underneath turns the
    /// other way.
    pub fn rotate_clockwise(&self) -> Self {
        self.turned(if self.is_mirrored() { -90 } else { 90 })
    }

    /// 2: turn what is shown a quarter counter-clockwise.
    pub fn rotate_counter_clockwise(&self) -> Self {
        self.turned(if self.is_mirrored() { 90 } else { -90 })
    }

    /// 3
    pub fn flip_horizontally(&self) -> Self {
        Self {
            flip_horizontal: !self.flip_horizontal,
            ..*self
        }
    }

    /// 4
    pub fn flip_vertically(&self) -> Self {
        Self {
            flip_vertical: !self.flip_vertical,
            ..*self
        }
    }

    /// 5
    pub fn toggle_grayscale(&self) -> Self {
        Self {
            grayscale: !self.grayscale,
            ..*self
        }
    }

    /// 6
    pub fn toggle_invert(&self) -> Self {
        Self {
            invert: !self.invert,
            ..*self
        }
    }

    /// The zoom, kept within 10%-800%; a change forgets what a reset saved.
    pub fn with_zoom(&self, zoom: f64) -> Self {
        let z = zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        if z == self.zoom {
            *self
        } else {
            Self {
                zoom: z,
                before_reset: None,
                ..*self
            }
        }
    }

    /// The wheel, + and -: multiply the zoom.
    pub fn zoom_by(&self, factor: f64) -> Self {
        self.with_zoom(self.zoom * factor)
    }

    /// The opacity, kept within 10%-100%; a change forgets what a reset saved.
    pub fn with_opacity(&self, opacity: f64) -> Self {
        let o = opacity.clamp(Self::MIN_OPACITY, Self::MAX_OPACITY);
        if o == self.opacity {
            *self
        } else {
            Self {
                opacity: o,
                before_reset: None,
                ..*self
            }
        }
    }

    /// Ctrl+wheel, Ctrl++ and Ctrl+-: the next 10% step up (+1) or down (-1); from between
    /// two steps, the nearer one in that direction.
    pub fn with_opacity_step(&self, direction: i32) -> Self {
        if direction == 0 {
            return *self;
        }
        let steps = self.opacity / Self::OPACITY_STEP;
        let next = if direction > 0 {
            (steps + EPSILON).floor() + 1.0
        } else {
            (steps - EPSILON).ceil() - 1.0
        };
        // C#'s Math.Round(value, 2): halves to even at two decimals.
        self.with_opacity((next * Self::OPACITY_STEP * 100.0).round_ties_even() / 100.0)
    }

    /// The menu's reset: 100% size and opacity, remembering what it replaced. At rest
    /// already, it keeps what an earlier reset remembered.
    pub fn reset(&self) -> Self {
        if self.is_at_rest() {
            *self
        } else {
            Self {
                zoom: 1.0,
                opacity: 1.0,
                before_reset: Some((self.zoom, self.opacity)),
                ..*self
            }
        }
    }

    /// Middle-click: reset to 100%, or, right after a reset, go back to what it replaced.
    /// Rotation, flips and effects stay as they are.
    pub fn toggle_reset(&self) -> Self {
        match self.before_reset {
            Some((zoom, opacity)) if self.is_at_rest() => Self {
                zoom,
                opacity,
                before_reset: None,
                ..*self
            },
            _ => self.reset(),
        }
    }

    fn turned(&self, degrees: i32) -> Self {
        Self {
            rotation: (self.rotation + degrees).rem_euclid(360),
            ..*self
        }
    }

    // ------------------------------------------------------------ PinRenderer ---

    /// The image a pin copies, saves and prints: its pixels with the pin's effects, turned
    /// and flipped exactly as the pin shows them, at the image's own resolution. Zoom and
    /// opacity are only how the pin is displayed and stay out of it. The effects, then the
    /// orientation; the image itself (the same `Arc`) when neither applies.
    pub fn render(&self, source: &Arc<BgraImage>) -> Arc<BgraImage> {
        self.orient(&self.effects(source))
    }

    /// The image with the state's grayscale and invert.
    pub fn effects(&self, source: &Arc<BgraImage>) -> Arc<BgraImage> {
        pixel_effects::apply(source, self.grayscale, self.invert)
    }

    /// The image turned and flipped by the state's [`orientation`](Self::orientation).
    pub fn orient(&self, image: &Arc<BgraImage>) -> Arc<BgraImage> {
        let orientation = self.orientation();
        if orientation.is_identity() {
            Arc::clone(image)
        } else {
            Arc::new(pixel_effects::orient(image, &orientation))
        }
    }
}

#[cfg(test)]
mod tests {
    //! A pin's view state (Snipaste's pin keys): 1/2 turn it a quarter, 3/4 flip what is seen,
    //! 5/6 toggle grayscale and invert, the wheel zooms, Ctrl+wheel steps the opacity, and a
    //! middle-click resets size and opacity, a second one bringing them back. Orientation is
    //! a screen matrix (y down, row vectors: "first A, then B" is A * B).

    use super::*;
    use crate::geom::Point;

    const START: PinTransformState = PinTransformState::IDENTITY;
    const QUARTER_TURN: Matrix = Matrix::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0); // clockwise on screen
    const MIRROR_X: Matrix = Matrix::new(-1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    const MIRROR_Y: Matrix = Matrix::new(1.0, 0.0, 0.0, -1.0, 0.0, 0.0);

    fn flipped(horizontal: bool, vertical: bool) -> PinTransformState {
        let state = if horizontal {
            START.flip_horizontally()
        } else {
            START
        };
        if vertical {
            state.flip_vertically()
        } else {
            state
        }
    }

    fn assert_close(expected: f64, actual: f64) {
        assert!(
            (expected - actual).abs() < 5e-11,
            "expected {expected}, got {actual}"
        );
    }

    // ---------------------------------------------------------------- rotation ---

    #[test]
    fn rotate_clockwise_steps_a_quarter_turn_at_a_time() {
        let once = START.rotate_clockwise();

        assert_eq!(90, once.rotation());
        assert_eq!(180, once.rotate_clockwise().rotation());
        assert_eq!(270, once.rotate_clockwise().rotate_clockwise().rotation());
    }

    #[test]
    fn rotate_counter_clockwise_from_upright_wraps_to_270() {
        assert_eq!(270, START.rotate_counter_clockwise().rotation());
    }

    #[test]
    fn four_quarter_turns_either_way_return_to_the_start() {
        let cw = START
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise();
        let ccw = START
            .rotate_counter_clockwise()
            .rotate_counter_clockwise()
            .rotate_counter_clockwise()
            .rotate_counter_clockwise();

        assert_eq!(START, cw);
        assert_eq!(START, ccw);
    }

    #[test]
    fn rotate_then_rotate_back_returns_to_the_start() {
        assert_eq!(START, START.rotate_clockwise().rotate_counter_clockwise());
    }

    #[test]
    fn rotate_clockwise_turns_the_right_edge_downwards() {
        let turned = START.rotate_clockwise().orientation();

        assert_eq!(QUARTER_TURN, turned);
        assert_eq!(Point::new(0.0, 1.0), turned.transform(Point::new(1.0, 0.0)));
    }

    #[test]
    fn identity_has_no_orientation() {
        assert!(START.orientation().is_identity());
        assert!(!START.quarter_turned());
    }

    // ---------------------------------------------------------------- flips ---

    #[test]
    fn flipping_twice_returns_to_the_start() {
        assert_eq!(START, START.flip_horizontally().flip_horizontally());
        assert_eq!(START, START.flip_vertically().flip_vertically());
    }

    #[test]
    fn flip_horizontally_mirrors_left_and_right() {
        assert_eq!(MIRROR_X, START.flip_horizontally().orientation());
        assert_eq!(MIRROR_Y, START.flip_vertically().orientation());
    }

    #[test]
    fn both_flips_look_like_a_half_turn() {
        let both_flips = START.flip_horizontally().flip_vertically();
        let half_turn = START.rotate_clockwise().rotate_clockwise();

        assert_eq!(half_turn.orientation(), both_flips.orientation());
    }

    #[test]
    fn flip_after_a_quarter_turn_mirrors_what_is_seen() {
        let state = START.rotate_clockwise().flip_horizontally();

        assert_eq!(QUARTER_TURN * MIRROR_X, state.orientation());
    }

    #[test]
    fn rotate_after_any_flips_turns_what_is_seen() {
        for clockwise in [true, false] {
            for (flip_h, flip_v) in [(false, false), (true, false), (false, true), (true, true)] {
                // Arrange: a pin already turned once and flipped, then turned again.
                let before = flipped(flip_h, flip_v).rotate_clockwise();
                let turn = if clockwise {
                    QUARTER_TURN
                } else {
                    QUARTER_TURN * QUARTER_TURN * QUARTER_TURN
                };

                // Act
                let after = if clockwise {
                    before.rotate_clockwise()
                } else {
                    before.rotate_counter_clockwise()
                };

                // Assert: what was on screen is turned as a whole, mirrored or not.
                assert_eq!(
                    before.orientation() * turn,
                    after.orientation(),
                    "flips ({flip_h}, {flip_v}), clockwise {clockwise}"
                );
            }
        }
    }

    #[test]
    fn four_quarter_turns_of_a_mirrored_pin_return_to_it() {
        let mirrored = START.flip_horizontally();

        let turned = mirrored
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise();

        assert_eq!(mirrored, turned);
    }

    #[test]
    fn quarter_turned_is_true_at_90_and_270_only() {
        assert!(START.rotate_clockwise().quarter_turned());
        assert!(!START.rotate_clockwise().rotate_clockwise().quarter_turned());
        assert!(START.rotate_counter_clockwise().quarter_turned());
    }

    // ---------------------------------------------------------------- effects ---

    #[test]
    fn toggle_grayscale_and_invert_switch_on_and_off_independently() {
        let gray = START.toggle_grayscale();
        let both = gray.toggle_invert();

        assert!(gray.grayscale());
        assert!(!gray.invert());
        assert!(both.grayscale() && both.invert());
        assert_eq!(START, both.toggle_grayscale().toggle_invert());
    }

    // ---------------------------------------------------------------- opacity ---

    #[test]
    fn with_opacity_step_moves_ten_percent() {
        for (from, direction, expected) in [(1.0, -1, 0.9), (0.5, 1, 0.6), (0.5, -1, 0.4)] {
            let state = START.with_opacity(from).with_opacity_step(direction);

            assert_close(expected, state.opacity());
        }
    }

    #[test]
    fn with_opacity_step_stops_at_ten_and_a_hundred_percent() {
        assert_eq!(1.0, START.with_opacity_step(1).opacity());
        assert_eq!(0.1, START.with_opacity(0.1).with_opacity_step(-1).opacity());
    }

    #[test]
    fn with_opacity_step_repeated_down_lands_exactly_on_ten_percent() {
        let state = (0..9).fold(START, |s, _| s.with_opacity_step(-1));

        assert_eq!(0.1, state.opacity());
    }

    #[test]
    fn with_opacity_step_from_between_steps_goes_to_the_next_step() {
        for (direction, expected) in [(1, 0.5), (-1, 0.4)] {
            assert_close(
                expected,
                START
                    .with_opacity(0.45)
                    .with_opacity_step(direction)
                    .opacity(),
            );
        }
    }

    #[test]
    fn with_opacity_is_clamped_to_ten_percent_and_opaque() {
        assert_eq!(0.1, START.with_opacity(0.0).opacity());
        assert_eq!(1.0, START.with_opacity(3.0).opacity());
    }

    // ---------------------------------------------------------------- zoom ---

    #[test]
    fn zoom_by_multiplies_the_zoom() {
        assert_close(2.0, START.zoom_by(2.0).zoom());
        assert_close(0.5, START.zoom_by(2.0).zoom_by(0.25).zoom());
    }

    #[test]
    fn zoom_is_clamped_between_ten_percent_and_eight_times() {
        assert_eq!(PinTransformState::MAX_ZOOM, START.zoom_by(100.0).zoom());
        assert_eq!(PinTransformState::MIN_ZOOM, START.zoom_by(0.001).zoom());
        assert_eq!(0.1, PinTransformState::MIN_ZOOM);
        assert_eq!(8.0, PinTransformState::MAX_ZOOM);
    }

    #[test]
    fn zoom_by_at_the_limit_returns_the_same_state() {
        let max = START.with_zoom(PinTransformState::MAX_ZOOM);

        assert_eq!(max, max.zoom_by(1.1));
    }

    // ---------------------------------------------------------------- reset ---

    #[test]
    fn toggle_reset_goes_to_a_hundred_percent_and_the_next_one_comes_back() {
        // Arrange
        let zoomed = START.with_zoom(2.5).with_opacity(0.6);

        // Act
        let reset = zoomed.toggle_reset();
        let restored = reset.toggle_reset();

        // Assert
        assert_eq!(1.0, reset.zoom());
        assert_eq!(1.0, reset.opacity());
        assert_eq!(2.5, restored.zoom());
        assert_eq!(0.6, restored.opacity());
        assert_eq!(None, restored.before_reset());
    }

    #[test]
    fn toggle_reset_at_a_hundred_percent_with_nothing_saved_changes_nothing() {
        assert_eq!(START, START.toggle_reset());
    }

    #[test]
    fn toggle_reset_keeps_the_orientation_and_effects() {
        let state = START
            .rotate_clockwise()
            .flip_vertically()
            .toggle_invert()
            .with_zoom(3.0);

        let reset = state.toggle_reset();

        assert_eq!(state.orientation(), reset.orientation());
        assert!(reset.invert());
        assert_eq!(state.orientation(), reset.toggle_reset().orientation());
    }

    #[test]
    fn zooming_after_a_reset_replaces_what_the_reset_saved() {
        // Arrange: reset from 2x, then zoom to 1.5x by hand.
        let rezoomed = START.with_zoom(2.0).toggle_reset().with_zoom(1.5);

        // Act: the next reset saves 1.5x, and the one after brings 1.5x back, not 2x.
        let reset = rezoomed.toggle_reset();

        // Assert
        assert_eq!(1.0, reset.zoom());
        assert_eq!(1.5, reset.toggle_reset().zoom());
    }

    #[test]
    fn changing_the_opacity_after_a_reset_forgets_the_saved_values() {
        let state = START.with_zoom(2.0).toggle_reset().with_opacity_step(-1);

        assert_eq!(None, state.before_reset());
    }

    #[test]
    fn reset_at_a_hundred_percent_keeps_what_an_earlier_reset_saved() {
        let reset = START.with_zoom(2.0).reset();

        let again = reset.reset();

        assert_eq!(reset, again);
        assert_eq!(2.0, again.toggle_reset().zoom());
    }

    // ------------------------------------------------------------ PinRenderer ---
    //
    // The image a pin copies, saves and prints: its pixels with the pin's effects and turned
    // and flipped exactly as it is shown, at the image's own resolution (zoom and opacity
    // are only how the pin is displayed).

    mod renderer {
        use super::*;
        use crate::color::Color;

        const RED: Color = Color::from_rgb(255, 0, 0);
        const BLUE: Color = Color::from_rgb(0, 0, 255);
        const GREEN: Color = Color::from_rgb(0, 255, 0);
        const WHITE: Color = Color::from_rgb(255, 255, 255);

        /// A bitmap from rows of opaque colours, top row first.
        fn image(rows: &[&[Color]]) -> Arc<BgraImage> {
            let (h, w) = (rows.len(), rows[0].len());
            let pixels = rows
                .iter()
                .flat_map(|row| row.iter())
                .flat_map(|c| [c.b, c.g, c.r, 255])
                .collect();
            Arc::new(BgraImage::from_pixels(w as u32, h as u32, pixels).unwrap())
        }

        fn pixel_at(bmp: &BgraImage, x: i32, y: i32) -> Color {
            bmp.pixel(x, y).unwrap()
        }

        #[test]
        fn render_untouched_is_the_image_itself() {
            let image = image(&[&[RED, BLUE]]);

            let rendered = START.with_zoom(3.0).with_opacity(0.5).render(&image);

            assert!(Arc::ptr_eq(&image, &rendered));
        }

        #[test]
        fn render_turned_clockwise_puts_the_left_edge_on_top() {
            let turned = START.rotate_clockwise().render(&image(&[&[RED, BLUE]]));

            assert_eq!(1, turned.width());
            assert_eq!(2, turned.height());
            assert_eq!(RED, pixel_at(&turned, 0, 0));
            assert_eq!(BLUE, pixel_at(&turned, 0, 1));
        }

        #[test]
        fn render_turned_counter_clockwise_puts_the_left_edge_at_the_bottom() {
            let turned = START
                .rotate_counter_clockwise()
                .render(&image(&[&[RED, BLUE]]));

            assert_eq!(BLUE, pixel_at(&turned, 0, 0));
            assert_eq!(RED, pixel_at(&turned, 0, 1));
        }

        #[test]
        fn render_flipped_horizontally_swaps_left_and_right() {
            let flipped = START.flip_horizontally().render(&image(&[&[RED, BLUE]]));

            assert_eq!(BLUE, pixel_at(&flipped, 0, 0));
            assert_eq!(RED, pixel_at(&flipped, 1, 0));
        }

        #[test]
        fn render_turned_then_flipped_matches_what_the_pin_shows() {
            // Arrange: R B / G W. A clockwise turn shows G R / W B; flipping that
            // horizontally shows R G / B W (the image mirrored along its diagonal).
            let image = image(&[&[RED, BLUE], &[GREEN, WHITE]]);

            // Act
            let shown = START.rotate_clockwise().flip_horizontally().render(&image);

            // Assert
            assert_eq!(RED, pixel_at(&shown, 0, 0));
            assert_eq!(GREEN, pixel_at(&shown, 1, 0));
            assert_eq!(BLUE, pixel_at(&shown, 0, 1));
            assert_eq!(WHITE, pixel_at(&shown, 1, 1));
        }

        #[test]
        fn render_with_effects_and_a_turn_applies_both() {
            let state = START.toggle_invert().rotate_clockwise();

            let shown = state.render(&image(&[&[RED, BLUE]]));

            assert_eq!(Color::from_rgb(0, 255, 255), pixel_at(&shown, 0, 0));
            assert_eq!(Color::from_rgb(255, 255, 0), pixel_at(&shown, 0, 1));
        }
    }
}
