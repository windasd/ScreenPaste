//! The custom colour swatches: colours chosen in the colour picker, kept next to the fixed
//! palette of the capture toolbar and persisted in settings.json as `CustomColors` (C#
//! `CaptureOverlayWindow.AddCustomColor` / `RemoveCustomColor`, and the same list in the
//! recording editor). At most [`MAX_CUSTOM_COLORS`], oldest first; a colour already in the
//! palette or the list is not added again. Pure, so it is unit tested.

use crate::color::Color;
use crate::editor::color_text;

/// How many custom swatches are kept; adding one more drops the oldest.
pub const MAX_CUSTOM_COLORS: usize = 8;

/// The capture toolbar's fixed swatches: red, orange, yellow, lime green, the accent blue,
/// black and white (WPF `Colors.Red`, `Colors.Orange`, `Colors.LimeGreen` ...).
pub const PALETTE: [Color; 7] = [
    Color::from_rgb(0xFF, 0x00, 0x00),
    Color::from_rgb(0xFF, 0xA5, 0x00),
    Color::from_rgb(0xFF, 0xEB, 0x3B),
    Color::from_rgb(0x32, 0xCD, 0x32),
    Color::from_rgb(0x3D, 0xA9, 0xFC),
    Color::BLACK,
    Color::WHITE,
];

/// The swatches settings.json holds: unreadable entries skipped, at most
/// [`MAX_CUSTOM_COLORS`] (the first ones, as the C# app read them).
pub fn read(list: &[String]) -> Vec<Color> {
    list.iter()
        .filter_map(|hex| color_text::parse(hex))
        .take(MAX_CUSTOM_COLORS)
        .collect()
}

/// The list as settings.json stores it: `#AARRGGBB`.
pub fn to_settings(colors: &[Color]) -> Vec<String> {
    colors.iter().map(|c| c.to_hex_argb()).collect()
}

/// `colors` with `color` added last, the oldest dropped past [`MAX_CUSTOM_COLORS`];
/// unchanged when the palette or the list already has it.
pub fn remember(colors: &[Color], color: Color) -> Vec<Color> {
    if PALETTE.contains(&color) || colors.contains(&color) {
        return colors.to_vec();
    }
    let skip = (colors.len() + 1).saturating_sub(MAX_CUSTOM_COLORS);
    colors
        .iter()
        .copied()
        .chain(std::iter::once(color))
        .skip(skip)
        .collect()
}

/// `colors` without `color` (a right-click on its swatch).
pub fn forget(colors: &[Color], color: Color) -> Vec<Color> {
    colors.iter().copied().filter(|&c| c != color).collect()
}

/// What a capture or an editor did to the swatches (from `start` to `now`) applied onto
/// `current`, the list as saved meanwhile by others: their additions and removals are kept.
pub fn merge(start: &[Color], now: &[Color], current: &[Color]) -> Vec<Color> {
    let kept: Vec<Color> = current
        .iter()
        .copied()
        .filter(|c| now.contains(c) || !start.contains(c))
        .collect();
    now.iter()
        .filter(|c| !start.contains(c))
        .fold(kept, |list, &c| remember(&list, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(v: u8) -> Color {
        Color::from_rgb(v, v, v)
    }

    #[test]
    fn merge_keeps_both_sides_additions_and_removals() {
        let (a, b, c, d) = (grey(1), grey(2), grey(3), grey(4));
        // this side removed a and added c; meanwhile another added d
        let merged = merge(&[a, b], &[b, c], &[a, b, d]);
        assert_eq!(merged, vec![b, d, c]);
    }

    #[test]
    fn reads_the_settings_list_skipping_bad_entries() {
        let list = vec![
            "#FF112233".to_owned(),
            "not a colour".to_owned(),
            "#445566".to_owned(),
        ];
        assert_eq!(
            read(&list),
            vec![
                Color::from_rgb(0x11, 0x22, 0x33),
                Color::from_rgb(0x44, 0x55, 0x66)
            ]
        );
    }

    #[test]
    fn reads_at_most_eight() {
        let list: Vec<String> = (1..=10).map(|v| grey(v).to_hex_argb()).collect();
        assert_eq!(read(&list).len(), MAX_CUSTOM_COLORS);
        assert_eq!(read(&list)[0], grey(1));
    }

    #[test]
    fn remembers_a_new_colour_last() {
        let list = remember(&[grey(1)], grey(2));
        assert_eq!(list, vec![grey(1), grey(2)]);
    }

    #[test]
    fn palette_and_known_colours_are_not_added_again() {
        let list = vec![grey(1)];
        assert_eq!(remember(&list, grey(1)), list);
        assert_eq!(remember(&list, Color::WHITE), list);
        assert_eq!(remember(&list, PALETTE[4]), list);
    }

    #[test]
    fn the_ninth_colour_drops_the_oldest() {
        let full: Vec<Color> = (1..=8).map(grey).collect();
        let list = remember(&full, grey(9));
        assert_eq!(list.len(), MAX_CUSTOM_COLORS);
        assert_eq!(list.first(), Some(&grey(2)));
        assert_eq!(list.last(), Some(&grey(9)));
    }

    #[test]
    fn forgets_a_colour() {
        assert_eq!(forget(&[grey(1), grey(2)], grey(1)), vec![grey(2)]);
        assert_eq!(forget(&[grey(1)], grey(3)), vec![grey(1)]);
    }

    #[test]
    fn writes_argb_hex() {
        assert_eq!(
            to_settings(&[Color::from_rgb(0x3D, 0xA9, 0xFC)]),
            vec!["#FF3DA9FC".to_owned()]
        );
    }
}
