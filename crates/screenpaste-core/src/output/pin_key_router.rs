//! What a key press, a typed character or a modifier tap does on a focused pin
//! (C# `Output/PinKeyRouter.cs`).

use crate::input::key::{Key, ModifierKeys};
use crate::input::shortcut_key::{KeyInput, ShortcutKey};
use crate::settings::shortcut_actions::{ShortcutAction, by_id, pin_shortcuts as ps};
use crate::settings::shortcut_map::ShortcutMap;

/// What a key press on a focused pin does. The keys are the user's ([`ShortcutMap`]); the
/// comments give Snipaste's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PinCommand {
    /// No binding: the key is left unhandled.
    #[default]
    None,
    /// Esc or Ctrl+W: recoverably, the paste hotkey brings it back.
    Close,
    /// Shift+Esc: for good.
    Destroy,
    /// 1.
    RotateClockwise,
    /// 2.
    RotateCounterClockwise,
    /// 3.
    FlipHorizontal,
    /// 4.
    FlipVertical,
    /// 5.
    ToggleGrayscale,
    /// 6.
    ToggleInvert,
    /// +.
    ZoomIn,
    /// -.
    ZoomOut,
    /// Ctrl++.
    OpacityUp,
    /// Ctrl+-.
    OpacityDown,
    /// Ctrl+C, Ctrl+Insert.
    Copy,
    /// Ctrl+Alt+C.
    CopyAsFile,
    /// Ctrl+S.
    Save,
    /// Ctrl+Shift+S.
    QuickSave,
    /// Ctrl+P.
    Print,
    /// Ctrl+Shift+P.
    OpenSettings,
    /// Arrows: the pin, a pixel at a time.
    Move,
    /// W/A/S/D: the cursor, a pixel at a time.
    NudgeCursor,
    /// The Menu (Apps) key.
    OpenMenu,
    /// Ctrl+V: show what the clipboard holds instead.
    PasteClipboard,
    /// Ctrl+Shift+C: the text a text pin was made from.
    CopyText,
    /// Ctrl+A: pick every shown pin, to move, fade or close them together.
    SelectAll,
    /// An Alt tap: the magnifier and colour picker over the pin.
    ToggleLoupe,
    /// C, the loupe showing: the colour under the cursor, as written.
    CopyLoupeColor,
    /// A Shift tap, the loupe showing: HEX, RGB, HSV.
    CycleLoupeFormat,
}

impl PinCommand {
    /// Whether a held key's auto-repeats run this command again: zoom, opacity and moves keep
    /// going; turns, flips, toggles and outputs happen once per press (C#
    /// `PinKeyRouter.RunsOnRepeat`).
    pub fn runs_on_repeat(self) -> bool {
        matches!(
            self,
            PinCommand::ZoomIn
                | PinCommand::ZoomOut
                | PinCommand::OpacityUp
                | PinCommand::OpacityDown
                | PinCommand::Move
                | PinCommand::NudgeCursor
        )
    }
}

/// A key press on a pin, as [`PinKeyRouter`] sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinKeyContext {
    /// The effective key ([`crate::input::key_input_normalizer`]).
    pub key: Key,
    pub modifiers: ModifierKeys,
    /// What the key types on the current keyboard layout with no modifier held ("=" for the
    /// US +/= key), or `None`; character keys (+, -) are matched by it.
    pub text: Option<String>,
    /// A keyboard auto-repeat of a held key.
    pub is_repeat: bool,
    /// The pin's loupe is on and showing a pixel, so C copies its colour.
    pub loupe_visible: bool,
}

/// A routed pin key: the command, and the action whose key it was, which tells a move or
/// nudge its direction ([`ShortcutAction::canonical`]).
#[derive(Debug, Clone, Copy)]
pub struct PinRoute {
    pub command: PinCommand,
    pub action: Option<&'static ShortcutAction>,
}

impl PinRoute {
    pub const NOTHING: PinRoute = PinRoute {
        command: PinCommand::None,
        action: None,
    };

    /// `command`, run by a key of the action `id`.
    fn of(command: PinCommand, id: &str) -> PinRoute {
        PinRoute {
            command,
            action: by_id(id),
        }
    }
}

/// Two routes are equal when they run the same command for the same action (by id).
impl PartialEq for PinRoute {
    fn eq(&self, other: &PinRoute) -> bool {
        self.command == other.command && self.action.map(|a| a.id) == other.action.map(|a| a.id)
    }
}

impl Eq for PinRoute {}

/// The outputs, tried before the other keys. QuickSave before Save, so a binding that extends
/// Save's wins.
const OUTPUTS: [(&str, PinCommand); 4] = [
    (ps::QUICK_SAVE, PinCommand::QuickSave),
    (ps::COPY, PinCommand::Copy),
    (ps::SAVE, PinCommand::Save),
    (ps::PRINT, PinCommand::Print),
];

const KEYS: [(&str, PinCommand); 18] = [
    (ps::COPY_AS_FILE, PinCommand::CopyAsFile),
    (ps::SETTINGS, PinCommand::OpenSettings),
    (ps::CLOSE, PinCommand::Close),
    (ps::PASTE, PinCommand::PasteClipboard),
    (ps::COPY_TEXT, PinCommand::CopyText),
    (ps::SELECT_ALL, PinCommand::SelectAll),
    (ps::ROTATE_CLOCKWISE, PinCommand::RotateClockwise),
    (
        ps::ROTATE_COUNTER_CLOCKWISE,
        PinCommand::RotateCounterClockwise,
    ),
    (ps::FLIP_HORIZONTAL, PinCommand::FlipHorizontal),
    (ps::FLIP_VERTICAL, PinCommand::FlipVertical),
    (ps::GRAYSCALE, PinCommand::ToggleGrayscale),
    (ps::INVERT, PinCommand::ToggleInvert),
    (ps::MENU, PinCommand::OpenMenu),
    (ps::ZOOM_IN, PinCommand::ZoomIn),
    (ps::ZOOM_OUT, PinCommand::ZoomOut),
    (ps::OPACITY_UP, PinCommand::OpacityUp),
    (ps::OPACITY_DOWN, PinCommand::OpacityDown),
    (ps::LOUPE, PinCommand::ToggleLoupe),
];

const PLAIN_ESC: ShortcutKey = ShortcutKey::chord(Key::Escape, ModifierKeys::NONE);

/// Maps a key press, a typed character or a modifier tap on a focused pin to a
/// [`PinCommand`], by the keys the user gave each action ([`ShortcutMap`], Snipaste's by
/// default). Pure, so the table is unit tested; the pin window runs the result. The outputs
/// are tried before the other keys, so one the user bound to another action's key wins, as a
/// gesture always did.
///
/// A cheap view over the map: build one per key event (`PinKeyRouter::new(&keys)`).
#[derive(Debug, Clone, Copy)]
pub struct PinKeyRouter<'a> {
    keys: &'a ShortcutMap,
}

impl<'a> PinKeyRouter<'a> {
    pub fn new(keys: &'a ShortcutMap) -> Self {
        Self { keys }
    }

    pub fn route(&self, ctx: &PinKeyContext) -> PinCommand {
        self.resolve(ctx).command
    }

    /// A modifier pressed and released on its own ([`crate::input::modifier_tap_tracker`]):
    /// Alt turns the loupe on and off; Shift, while it shows, cycles its colour format.
    pub fn route_tap(&self, tapped: ModifierKeys, ctx: &PinKeyContext) -> PinCommand {
        self.resolve_tap(tapped, ctx).command
    }

    pub fn resolve_tap(&self, tapped: ModifierKeys, ctx: &PinKeyContext) -> PinRoute {
        self.decide(&KeyInput::tapped(tapped), ctx)
    }

    /// A typed character no key-down claimed (Shift+= typing +, an AltGr symbol).
    pub fn route_text(&self, text: &str, ctx: &PinKeyContext) -> PinCommand {
        self.resolve_text(text, ctx).command
    }

    pub fn resolve(&self, ctx: &PinKeyContext) -> PinRoute {
        let input = KeyInput::press_with_layout_text(ctx.key, ctx.modifiers, ctx.text.as_deref());
        // Destroying goes first, then closing by Esc: whatever else is held with Esc (Ctrl,
        // Alt), it closes, as it always did, as long as Esc is a close key.
        if self.has(ps::DESTROY, &input) {
            return PinRoute::of(PinCommand::Destroy, ps::DESTROY);
        }
        if ctx.key == Key::Escape && self.keys.for_id(ps::CLOSE).contains(&PLAIN_ESC) {
            return PinRoute::of(PinCommand::Close, ps::CLOSE);
        }
        self.decide(&input, ctx)
    }

    pub fn resolve_text(&self, text: &str, ctx: &PinKeyContext) -> PinRoute {
        self.decide(&KeyInput::typed(text), ctx)
    }

    fn decide(&self, input: &KeyInput, ctx: &PinKeyContext) -> PinRoute {
        let loupe: &[(&str, PinCommand)] = if ctx.loupe_visible {
            &[
                (ps::COPY_COLOR, PinCommand::CopyLoupeColor),
                (ps::COLOR_FORMAT, PinCommand::CycleLoupeFormat),
            ]
        } else {
            &[]
        };
        let moves = ps::MOVES.map(|id| (id, PinCommand::Move));
        let nudges = ps::NUDGES.map(|id| (id, PinCommand::NudgeCursor));

        [(ps::DESTROY, PinCommand::Destroy)]
            .iter()
            .chain(&OUTPUTS)
            .chain(loupe)
            .chain(&KEYS)
            .chain(&moves)
            .chain(&nudges)
            .find(|&&(id, _)| self.has(id, input))
            .map_or(PinRoute::NOTHING, |&(id, command)| {
                PinRoute::of(command, id)
            })
    }

    fn has(&self, id: &str, input: &KeyInput) -> bool {
        self.keys.matches(id, input)
    }
}

#[cfg(test)]
mod tests;
