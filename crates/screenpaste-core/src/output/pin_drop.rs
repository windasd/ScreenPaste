//! Port of `src/ScreenPaste/Output/PinDrop.cs`.
//!
//! Dropping image files on a pin (Snipaste): the first file that loads replaces what the pin
//! shows, or with Shift opens a new pin. Pure, so it is unit tested; PinWindow does the
//! loading and the showing.

use std::ops::BitOr;

use crate::input::key::ModifierKeys;

/// What a file dropped on a pin does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinDropAction {
    /// No image among the files: nothing changes.
    Reject,
    /// The pin shows the image instead.
    Replace,
    /// Shift held: a new pin opens with the image, at the drop point.
    NewPin,
}

/// The keys and buttons held during a drag and drop, with WPF's `DragDropKeyStates` values
/// (the OLE `grfKeyState` bits: `MK_LBUTTON` 1, `MK_RBUTTON` 2, `MK_SHIFT` 4, `MK_CONTROL` 8,
/// `MK_MBUTTON` 16, `MK_ALT` 32).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DragDropKeyStates(u32);

impl DragDropKeyStates {
    pub const NONE: DragDropKeyStates = DragDropKeyStates(0);
    pub const LEFT_MOUSE_BUTTON: DragDropKeyStates = DragDropKeyStates(1);
    pub const RIGHT_MOUSE_BUTTON: DragDropKeyStates = DragDropKeyStates(2);
    pub const SHIFT_KEY: DragDropKeyStates = DragDropKeyStates(4);
    pub const CONTROL_KEY: DragDropKeyStates = DragDropKeyStates(8);
    pub const MIDDLE_MOUSE_BUTTON: DragDropKeyStates = DragDropKeyStates(16);
    pub const ALT_KEY: DragDropKeyStates = DragDropKeyStates(32);

    pub const fn from_bits(bits: u32) -> DragDropKeyStates {
        DragDropKeyStates(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Every flag of `other` is set (WPF `HasFlag`).
    pub const fn contains(self, other: DragDropKeyStates) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for DragDropKeyStates {
    type Output = DragDropKeyStates;
    fn bitor(self, rhs: DragDropKeyStates) -> DragDropKeyStates {
        DragDropKeyStates(self.0 | rhs.0)
    }
}

/// What a drop does: nothing without an image, else a replacement, or a new pin with Shift.
pub fn decide(modifiers: ModifierKeys, image_loaded: bool) -> PinDropAction {
    if !image_loaded {
        PinDropAction::Reject
    } else if modifiers.contains(ModifierKeys::SHIFT) {
        PinDropAction::NewPin
    } else {
        PinDropAction::Replace
    }
}

/// The keys held as the drop happened. They come with the drop rather than from the
/// keyboard state: the files are dragged from another app, which has the keyboard meanwhile.
pub fn modifiers_of(keys: DragDropKeyStates) -> ModifierKeys {
    [
        (DragDropKeyStates::SHIFT_KEY, ModifierKeys::SHIFT),
        (DragDropKeyStates::CONTROL_KEY, ModifierKeys::CONTROL),
        (DragDropKeyStates::ALT_KEY, ModifierKeys::ALT),
    ]
    .into_iter()
    .filter(|(key, _)| keys.contains(*key))
    .fold(ModifierKeys::NONE, |all, (_, modifier)| all | modifier)
}

/// The first of `paths` that `load` turns into an image, trying no more after it; `None`
/// when none does. Blank paths are skipped without being tried.
pub fn first_loadable<I, S, T>(paths: I, mut load: impl FnMut(&str) -> Option<T>) -> Option<T>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    paths
        .into_iter()
        .filter(|p| !p.as_ref().trim().is_empty())
        .find_map(|p| load(p.as_ref()))
}

#[cfg(test)]
mod tests {
    //! Dropping a file on a pin (Snipaste): an image replaces what the pin shows, with Shift
    //! it opens a new pin instead, and anything that is not an image is turned away. Of
    //! several files the first one that loads is used.

    use super::*;

    const NONE: ModifierKeys = ModifierKeys::NONE;
    const CTRL: ModifierKeys = ModifierKeys::CONTROL;
    const SHIFT: ModifierKeys = ModifierKeys::SHIFT;
    const ALT: ModifierKeys = ModifierKeys::ALT;

    // ---------------------------------------------------------------- decision ---

    #[test]
    fn an_image_replaces_the_pin_or_with_shift_opens_a_new_one() {
        for (modifiers, expected) in [
            (NONE, PinDropAction::Replace),
            (CTRL, PinDropAction::Replace),
            (ALT, PinDropAction::Replace),
            (SHIFT, PinDropAction::NewPin),
            (CTRL | SHIFT, PinDropAction::NewPin),
        ] {
            assert_eq!(expected, decide(modifiers, true), "{modifiers:?}");
        }
    }

    #[test]
    fn a_file_that_is_not_an_image_is_turned_away() {
        for modifiers in [NONE, SHIFT] {
            assert_eq!(PinDropAction::Reject, decide(modifiers, false));
        }
    }

    // ---------------------------------------------------------------- modifiers ---

    #[test]
    fn modifiers_of_reads_the_keys_held_during_the_drop() {
        type K = DragDropKeyStates;
        for (keys, expected) in [
            (K::NONE, NONE),
            (K::LEFT_MOUSE_BUTTON, NONE),
            (K::SHIFT_KEY, SHIFT),
            (K::SHIFT_KEY | K::LEFT_MOUSE_BUTTON, SHIFT),
            (K::CONTROL_KEY, CTRL),
            (K::ALT_KEY, ALT),
            (K::CONTROL_KEY | K::SHIFT_KEY, CTRL | SHIFT),
        ] {
            assert_eq!(expected, modifiers_of(keys), "{keys:?}");
        }
    }

    // ---------------------------------------------------------------- which file ---

    /// A stand-in for ImageLoader.TryLoad: only .png files "load".
    fn load(path: &str) -> Option<String> {
        path.to_ascii_lowercase()
            .ends_with(".png")
            .then(|| format!("image:{path}"))
    }

    #[test]
    fn first_loadable_skips_files_that_do_not_load() {
        let loaded = first_loadable(["notes.txt", "shot.png", "other.png"], load);

        assert_eq!(Some("image:shot.png".to_owned()), loaded);
    }

    #[test]
    fn first_loadable_stops_at_the_first_image() {
        let mut tried = Vec::new();

        first_loadable(["a.png", "b.png"], |path| {
            tried.push(path.to_owned());
            load(path)
        });

        assert_eq!(vec!["a.png"], tried);
    }

    #[test]
    fn first_loadable_with_no_image_among_the_files_gives_none() {
        assert_eq!(None, first_loadable(["a.txt", "b.doc"], load));
    }

    #[test]
    fn first_loadable_with_no_files_gives_none() {
        assert_eq!(None, first_loadable(Vec::<String>::new(), load));
        // A drop with no file list at all (C# null).
        let no_list: Option<Vec<String>> = None;
        assert_eq!(None, first_loadable(no_list.into_iter().flatten(), load));
    }

    #[test]
    fn first_loadable_skips_blank_paths() {
        let mut tried = Vec::new();

        let loaded = first_loadable(["", "  ", "a.png"], |path| {
            tried.push(path.to_owned());
            load(path)
        });

        assert_eq!(Some("image:a.png".to_owned()), loaded);
        assert_eq!(vec!["a.png"], tried);
    }
}
