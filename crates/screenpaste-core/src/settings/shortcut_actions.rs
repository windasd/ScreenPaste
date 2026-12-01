//! The table of every rebindable in-app action of the capture and the pins
//! (C# `Settings/ShortcutActions.cs`).

use std::collections::HashMap;
use std::fmt;
use std::ops::{BitAnd, BitOr};
use std::sync::OnceLock;

use super::app_settings::AppSettings;
use crate::editor::tool_kind::ToolKind;
use crate::editor::tool_shortcuts::SNIPASTE_LAYOUT;
use crate::input::key::{Key, ModifierKeys};
use crate::input::key_chord::KeyChord;
use crate::input::shortcut_key::ShortcutKey;

/// Where an in-app shortcut works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutArea {
    Capture,
    Pin,
}

/// When an action can run, so the settings window warns only about keys two actions really
/// share (Space takes the detected area while framing, toggles the toolbar while annotating,
/// and moves the area while a button is held: no clash). Flags, like C#'s `[Flags]` enum.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShortcutContexts(u8);

impl ShortcutContexts {
    pub const NONE: ShortcutContexts = ShortcutContexts(0);
    /// Framing the area, no button held.
    pub const SELECTING: ShortcutContexts = ShortcutContexts(1);
    /// Framing the area with the left button held.
    pub const SELECTING_DRAG: ShortcutContexts = ShortcutContexts(2);
    /// Annotating, no button held.
    pub const EDITING: ShortcutContexts = ShortcutContexts(4);
    /// Annotating with the left button held: drawing, moving or resizing.
    pub const EDITING_DRAG: ShortcutContexts = ShortcutContexts(8);
    /// A focused pin.
    pub const PIN: ShortcutContexts = ShortcutContexts(16);

    /// Either phase, no button held.
    pub const IDLE: ShortcutContexts = Self::SELECTING.union(Self::EDITING);
    /// Anywhere in the capture.
    pub const CAPTURE: ShortcutContexts = Self::SELECTING
        .union(Self::SELECTING_DRAG)
        .union(Self::EDITING)
        .union(Self::EDITING_DRAG);

    const ALL_BITS: u8 = 0b1_1111;

    pub const fn from_bits(bits: u8) -> ShortcutContexts {
        ShortcutContexts(bits & Self::ALL_BITS)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Every flag of `other` is set.
    pub const fn contains(self, other: ShortcutContexts) -> bool {
        self.0 & other.0 == other.0
    }

    /// Any flag of `other` is set: two actions with intersecting contexts can run at once.
    pub const fn intersects(self, other: ShortcutContexts) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn union(self, other: ShortcutContexts) -> ShortcutContexts {
        ShortcutContexts(self.0 | other.0)
    }
}

impl fmt::Debug for ShortcutContexts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("None");
        }
        let names = [
            (Self::SELECTING, "Selecting"),
            (Self::SELECTING_DRAG, "SelectingDrag"),
            (Self::EDITING, "Editing"),
            (Self::EDITING_DRAG, "EditingDrag"),
            (Self::PIN, "Pin"),
        ];
        let parts: Vec<&str> = names
            .iter()
            .filter(|(c, _)| self.contains(*c))
            .map(|&(_, n)| n)
            .collect();
        f.write_str(&parts.join(" | "))
    }
}

impl BitOr for ShortcutContexts {
    type Output = ShortcutContexts;
    fn bitor(self, rhs: ShortcutContexts) -> ShortcutContexts {
        self.union(rhs)
    }
}

impl BitAnd for ShortcutContexts {
    type Output = ShortcutContexts;
    fn bitand(self, rhs: ShortcutContexts) -> ShortcutContexts {
        ShortcutContexts(self.0 & rhs.0)
    }
}

/// Reads an action's old single-gesture setting (CopyHotkey ...).
pub type LegacyGet = fn(&AppSettings) -> &str;
/// Writes an action's old single-gesture setting.
pub type LegacySet = fn(&mut AppSettings, String);

/// One action of the capture or a pin the user can bind keys to: its settings id, where and
/// when it works, its label (a Loc key, with `label_arg` for an arrow), and its default keys
/// ([`ShortcutKey`] text). A directional action names the key its executor reads the
/// direction from (`canonical`); a tool action, its tool. The few that had a single gesture
/// setting before (CopyHotkey ...) read it when settings.json has no list for them, and the
/// capture's keep it in step (the recording editor reads it).
#[derive(Debug, Clone)]
pub struct ShortcutAction {
    pub id: &'static str,
    pub area: ShortcutArea,
    pub group: &'static str,
    pub label_key: &'static str,
    pub defaults: Vec<String>,
    pub contexts: ShortcutContexts,
    pub label_arg: Option<&'static str>,
    pub canonical: Option<KeyChord>,
    pub tool: Option<ToolKind>,
    pub legacy_get: Option<LegacyGet>,
    pub legacy_set: Option<LegacySet>,
    default_keys: Vec<ShortcutKey>,
}

impl ShortcutAction {
    pub fn new<S: Into<String>>(
        id: &'static str,
        area: ShortcutArea,
        group: &'static str,
        label_key: &'static str,
        defaults: impl IntoIterator<Item = S>,
        contexts: ShortcutContexts,
    ) -> Self {
        let defaults: Vec<String> = defaults.into_iter().map(Into::into).collect();
        let default_keys = defaults
            .iter()
            .map(String::as_str)
            .filter_map(ShortcutKey::parse)
            .collect();
        Self {
            id,
            area,
            group,
            label_key,
            defaults,
            contexts,
            label_arg: None,
            canonical: None,
            tool: None,
            legacy_get: None,
            legacy_set: None,
            default_keys,
        }
    }

    /// The parsed [`ShortcutAction::defaults`], unreadable ones skipped.
    pub fn default_keys(&self) -> &[ShortcutKey] {
        &self.default_keys
    }

    pub fn with_label_arg(self, label_arg: &'static str) -> Self {
        Self {
            label_arg: Some(label_arg),
            ..self
        }
    }

    pub fn with_canonical(self, canonical: KeyChord) -> Self {
        Self {
            canonical: Some(canonical),
            ..self
        }
    }

    pub fn with_tool(self, tool: ToolKind) -> Self {
        Self {
            tool: Some(tool),
            ..self
        }
    }

    pub fn with_legacy_get(self, get: LegacyGet) -> Self {
        Self {
            legacy_get: Some(get),
            ..self
        }
    }

    pub fn with_legacy(self, get: LegacyGet, set: LegacySet) -> Self {
        Self {
            legacy_get: Some(get),
            legacy_set: Some(set),
            ..self
        }
    }
}

/// The capture overlay's action ids (settings.json keys of `AppSettings::key_bindings`).
pub mod capture_shortcuts {
    use super::{ShortcutArea, all};
    use crate::editor::tool_kind::ToolKind;

    pub const ESCAPE: &str = "capture.escape";
    pub const DETECT_MODE: &str = "capture.detectMode";
    pub const ACCEPT_DETECTED: &str = "capture.acceptDetected";
    pub const HOLD_TO_MOVE: &str = "capture.holdToMove";
    pub const SCREEN_AREA: &str = "capture.screenArea";
    pub const GUIDE_LINES: &str = "capture.guideLines";
    pub const NUDGE_UP: &str = "capture.nudgeUp";
    pub const NUDGE_DOWN: &str = "capture.nudgeDown";
    pub const NUDGE_LEFT: &str = "capture.nudgeLeft";
    pub const NUDGE_RIGHT: &str = "capture.nudgeRight";
    pub const MOVE_UP: &str = "capture.moveUp";
    pub const MOVE_DOWN: &str = "capture.moveDown";
    pub const MOVE_LEFT: &str = "capture.moveLeft";
    pub const MOVE_RIGHT: &str = "capture.moveRight";
    pub const GROW_UP: &str = "capture.growUp";
    pub const GROW_DOWN: &str = "capture.growDown";
    pub const GROW_LEFT: &str = "capture.growLeft";
    pub const GROW_RIGHT: &str = "capture.growRight";
    pub const SHRINK_UP: &str = "capture.shrinkUp";
    pub const SHRINK_DOWN: &str = "capture.shrinkDown";
    pub const SHRINK_LEFT: &str = "capture.shrinkLeft";
    pub const SHRINK_RIGHT: &str = "capture.shrinkRight";
    pub const COPY: &str = "capture.copy";
    pub const SAVE: &str = "capture.save";
    pub const QUICK_SAVE: &str = "capture.quickSave";
    pub const PIN: &str = "capture.pin";
    pub const PRINT: &str = "capture.print";
    pub const COPY_AS_FILE: &str = "capture.copyAsFile";
    pub const COPY_SIZE: &str = "capture.copySize";
    pub const ENTER_ACTION: &str = "capture.enterAction";
    pub const TOGGLE_TOOLBAR: &str = "capture.toggleToolbar";
    pub const UNDO: &str = "capture.undo";
    pub const REDO: &str = "capture.redo";
    pub const CLEAR_ALL: &str = "capture.clearAll";
    pub const DELETE: &str = "capture.delete";
    pub const COPY_ANNOTATION: &str = "capture.copyAnnotation";
    pub const PASTE_ANNOTATION: &str = "capture.pasteAnnotation";
    pub const PEN_SIZE_DOWN: &str = "capture.penSizeDown";
    pub const PEN_SIZE_UP: &str = "capture.penSizeUp";
    pub const NUMBER_DOWN: &str = "capture.numberDown";
    pub const NUMBER_UP: &str = "capture.numberUp";
    pub const PICK_COLOR: &str = "capture.pickColor";
    pub const TOOL_VARIANT: &str = "capture.toolVariant";
    pub const NEXT_TOOL: &str = "capture.nextTool";
    pub const PREVIOUS_TOOL: &str = "capture.previousTool";
    pub const TOOL_SHAPE: &str = "capture.tool.shape";
    pub const TOOL_LINE: &str = "capture.tool.line";
    pub const TOOL_MARKER: &str = "capture.tool.marker";
    pub const TOOL_HIGHLIGHTER: &str = "capture.tool.highlighter";
    pub const TOOL_BLUR: &str = "capture.tool.blur";
    pub const TOOL_TEXT: &str = "capture.tool.text";
    pub const TOOL_NUMBER: &str = "capture.tool.number";
    pub const TOOL_MAGNIFY: &str = "capture.tool.magnify";
    pub const TOOL_ERASER: &str = "capture.tool.eraser";
    pub const TOOL_STICKER: &str = "capture.tool.sticker";
    pub const COPY_COLOR: &str = "capture.copyColor";
    pub const COLOR_FORMAT: &str = "capture.colorFormat";
    pub const TOGGLE_CURSOR: &str = "capture.toggleCursor";
    pub const PREVIOUS_REGION: &str = "capture.previousRegion";
    pub const NEXT_REGION: &str = "capture.nextRegion";
    pub const HISTORY_PREVIOUS: &str = "capture.historyPrevious";
    pub const HISTORY_NEXT: &str = "capture.historyNext";
    pub const REFRESH: &str = "capture.refresh";

    pub const NUDGES: [&str; 4] = [NUDGE_UP, NUDGE_DOWN, NUDGE_LEFT, NUDGE_RIGHT];
    pub const MOVES: [&str; 4] = [MOVE_UP, MOVE_DOWN, MOVE_LEFT, MOVE_RIGHT];
    pub const GROWS: [&str; 4] = [GROW_UP, GROW_DOWN, GROW_LEFT, GROW_RIGHT];
    pub const SHRINKS: [&str; 4] = [SHRINK_UP, SHRINK_DOWN, SHRINK_LEFT, SHRINK_RIGHT];

    /// The tool keys, in Snipaste's Ctrl+1..9, Ctrl+0 order.
    pub const TOOLS: [&str; 10] = [
        TOOL_SHAPE,
        TOOL_LINE,
        TOOL_MARKER,
        TOOL_HIGHLIGHTER,
        TOOL_BLUR,
        TOOL_TEXT,
        TOOL_NUMBER,
        TOOL_MAGNIFY,
        TOOL_ERASER,
        TOOL_STICKER,
    ];

    /// The action that picks `tool`, or `None`.
    pub fn for_tool(tool: ToolKind) -> Option<&'static str> {
        all()
            .iter()
            .find(|a| a.area == ShortcutArea::Capture && a.tool == Some(tool))
            .map(|a| a.id)
    }
}

/// A pin's action ids (settings.json keys of `AppSettings::key_bindings`).
pub mod pin_shortcuts {
    pub const CLOSE: &str = "pin.close";
    pub const DESTROY: &str = "pin.destroy";
    pub const MENU: &str = "pin.menu";
    pub const SETTINGS: &str = "pin.settings";
    pub const SELECT_ALL: &str = "pin.selectAll";
    pub const MOVE_UP: &str = "pin.moveUp";
    pub const MOVE_DOWN: &str = "pin.moveDown";
    pub const MOVE_LEFT: &str = "pin.moveLeft";
    pub const MOVE_RIGHT: &str = "pin.moveRight";
    pub const NUDGE_UP: &str = "pin.nudgeUp";
    pub const NUDGE_DOWN: &str = "pin.nudgeDown";
    pub const NUDGE_LEFT: &str = "pin.nudgeLeft";
    pub const NUDGE_RIGHT: &str = "pin.nudgeRight";
    pub const ROTATE_CLOCKWISE: &str = "pin.rotateClockwise";
    pub const ROTATE_COUNTER_CLOCKWISE: &str = "pin.rotateCounterClockwise";
    pub const FLIP_HORIZONTAL: &str = "pin.flipHorizontal";
    pub const FLIP_VERTICAL: &str = "pin.flipVertical";
    pub const GRAYSCALE: &str = "pin.grayscale";
    pub const INVERT: &str = "pin.invert";
    pub const ZOOM_IN: &str = "pin.zoomIn";
    pub const ZOOM_OUT: &str = "pin.zoomOut";
    pub const OPACITY_UP: &str = "pin.opacityUp";
    pub const OPACITY_DOWN: &str = "pin.opacityDown";
    pub const COPY: &str = "pin.copy";
    pub const COPY_AS_FILE: &str = "pin.copyAsFile";
    pub const SAVE: &str = "pin.save";
    pub const QUICK_SAVE: &str = "pin.quickSave";
    pub const PRINT: &str = "pin.print";
    pub const PASTE: &str = "pin.paste";
    pub const COPY_TEXT: &str = "pin.copyText";
    pub const LOUPE: &str = "pin.loupe";
    pub const COPY_COLOR: &str = "pin.copyColor";
    pub const COLOR_FORMAT: &str = "pin.colorFormat";

    pub const MOVES: [&str; 4] = [MOVE_UP, MOVE_DOWN, MOVE_LEFT, MOVE_RIGHT];
    pub const NUDGES: [&str; 4] = [NUDGE_UP, NUDGE_DOWN, NUDGE_LEFT, NUDGE_RIGHT];
}

pub const GROUP_SELECT: &str = "keys.group.select";
pub const GROUP_REGION: &str = "keys.group.region";
pub const GROUP_OUTPUT: &str = "keys.group.output";
pub const GROUP_ANNOTATE: &str = "keys.group.annotate";
pub const GROUP_TOOLS: &str = "keys.group.tools";
pub const GROUP_LOUPE: &str = "keys.group.loupe";
pub const GROUP_SNIP: &str = "keys.group.snip";
pub const GROUP_PIN: &str = "keys.group.pin";
pub const GROUP_PIN_VIEW: &str = "keys.group.pinView";
pub const GROUP_PIN_OUTPUT: &str = "keys.group.pinOutput";
pub const GROUP_PIN_LOUPE: &str = "keys.group.pinLoupe";

/// The table of every rebindable in-app action, in the order the settings window lists them.
/// The defaults are Snipaste's keys; [`super::shortcut_map::ShortcutMap`] applies the user's
/// changes.
pub fn all() -> &'static [ShortcutAction] {
    static ALL: OnceLock<Vec<ShortcutAction>> = OnceLock::new();
    ALL.get_or_init(|| capture().into_iter().chain(pins()).collect())
}

/// The action with settings id `id`, or `None`.
pub fn by_id(id: &str) -> Option<&'static ShortcutAction> {
    static INDEX: OnceLock<HashMap<&'static str, &'static ShortcutAction>> = OnceLock::new();
    INDEX
        .get_or_init(|| all().iter().map(|a| (a.id, a)).collect())
        .get(id)
        .copied()
}

struct Direction {
    arrow: &'static str,
    arrow_key: Key,
    wasd: Key,
}

const DIRECTIONS: [Direction; 4] = [
    Direction {
        arrow: "↑",
        arrow_key: Key::Up,
        wasd: Key::W,
    },
    Direction {
        arrow: "↓",
        arrow_key: Key::Down,
        wasd: Key::S,
    },
    Direction {
        arrow: "←",
        arrow_key: Key::Left,
        wasd: Key::A,
    },
    Direction {
        arrow: "→",
        arrow_key: Key::Right,
        wasd: Key::D,
    },
];

const GESTURE: ShortcutContexts = ShortcutContexts::EDITING.union(ShortcutContexts::EDITING_DRAG);

/// One action per direction, each defaulting to its canonical key (which its executor reads
/// the direction from) and labelled with its arrow.
fn directional(
    ids: [&'static str; 4],
    area: ShortcutArea,
    group: &'static str,
    label_key: &'static str,
    contexts: ShortcutContexts,
    canonical: fn(&Direction) -> KeyChord,
) -> Vec<ShortcutAction> {
    DIRECTIONS
        .iter()
        .zip(ids)
        .map(|(direction, id)| {
            let chord = canonical(direction);
            ShortcutAction::new(id, area, group, label_key, [chord.to_string()], contexts)
                .with_label_arg(direction.arrow)
                .with_canonical(chord)
        })
        .collect()
}

/// [`ShortcutAction::new`] for a row of the table, its defaults written out.
fn act(
    id: &'static str,
    area: ShortcutArea,
    group: &'static str,
    label_key: &'static str,
    defaults: &[&str],
    contexts: ShortcutContexts,
) -> ShortcutAction {
    ShortcutAction::new(
        id,
        area,
        group,
        label_key,
        defaults.iter().copied(),
        contexts,
    )
}

fn capture() -> Vec<ShortcutAction> {
    use ShortcutContexts as Cx;
    use capture_shortcuts as cs;
    const C: ShortcutArea = ShortcutArea::Capture;

    let select = [
        act(
            cs::DETECT_MODE,
            C,
            GROUP_SELECT,
            "keys.detectMode",
            &["Tab"],
            Cx::SELECTING,
        ),
        act(
            cs::ACCEPT_DETECTED,
            C,
            GROUP_SELECT,
            "keys.acceptDetected",
            &["Space"],
            Cx::SELECTING,
        ),
        act(
            cs::HOLD_TO_MOVE,
            C,
            GROUP_SELECT,
            "keys.holdToMove",
            &["Space"],
            Cx::SELECTING_DRAG | Cx::EDITING_DRAG,
        ),
        act(
            cs::SCREEN_AREA,
            C,
            GROUP_SELECT,
            "keys.screenArea",
            &["Ctrl+A"],
            Cx::IDLE,
        ),
        act(
            cs::GUIDE_LINES,
            C,
            GROUP_SELECT,
            "keys.guideLines",
            &["Alt"],
            Cx::SELECTING,
        ),
    ];
    let nudges = directional(
        cs::NUDGES,
        C,
        GROUP_SELECT,
        "keys.nudgeCursor",
        Cx::CAPTURE,
        |d| KeyChord::new(d.wasd, ModifierKeys::NONE),
    );
    let moves = directional(
        cs::MOVES,
        C,
        GROUP_REGION,
        "keys.moveArea",
        Cx::SELECTING | Cx::SELECTING_DRAG | Cx::EDITING,
        |d| KeyChord::new(d.arrow_key, ModifierKeys::NONE),
    );
    let grows = directional(
        cs::GROWS,
        C,
        GROUP_REGION,
        "keys.growArea",
        Cx::EDITING,
        |d| KeyChord::new(d.arrow_key, ModifierKeys::CONTROL),
    );
    let shrinks = directional(
        cs::SHRINKS,
        C,
        GROUP_REGION,
        "keys.shrinkArea",
        Cx::EDITING,
        |d| KeyChord::new(d.arrow_key, ModifierKeys::SHIFT),
    );

    let output = [
        act(
            cs::COPY,
            C,
            GROUP_OUTPUT,
            "action.copy",
            &["Ctrl+C", "Ctrl+Insert"],
            GESTURE,
        )
        .with_legacy(|s| s.copy_hotkey.as_str(), |s, v| s.copy_hotkey = v),
        act(
            cs::SAVE,
            C,
            GROUP_OUTPUT,
            "action.save",
            &["Ctrl+S"],
            GESTURE,
        )
        .with_legacy(|s| s.save_hotkey.as_str(), |s, v| s.save_hotkey = v),
        act(
            cs::QUICK_SAVE,
            C,
            GROUP_OUTPUT,
            "set.quickSave",
            &["Ctrl+Shift+S"],
            GESTURE,
        )
        .with_legacy(
            |s| s.quick_save_hotkey.as_str(),
            |s, v| s.quick_save_hotkey = v,
        ),
        act(cs::PIN, C, GROUP_OUTPUT, "action.pin", &["Ctrl+T"], GESTURE)
            .with_legacy(|s| s.pin_hotkey.as_str(), |s, v| s.pin_hotkey = v),
        act(
            cs::PRINT,
            C,
            GROUP_OUTPUT,
            "set.print",
            &["Ctrl+P"],
            GESTURE,
        )
        .with_legacy(|s| s.print_hotkey.as_str(), |s, v| s.print_hotkey = v),
        act(
            cs::COPY_AS_FILE,
            C,
            GROUP_OUTPUT,
            "pin.copyFile",
            &["Ctrl+Alt+C"],
            Cx::EDITING,
        ),
        act(
            cs::COPY_SIZE,
            C,
            GROUP_OUTPUT,
            "keys.copySize",
            &["V"],
            Cx::EDITING,
        ),
        act(
            cs::ENTER_ACTION,
            C,
            GROUP_OUTPUT,
            "keys.enterAction",
            &["Enter"],
            Cx::EDITING,
        ),
        act(
            cs::TOGGLE_TOOLBAR,
            C,
            GROUP_OUTPUT,
            "keys.toggleToolbar",
            &["Space"],
            Cx::EDITING,
        ),
        act(
            cs::ESCAPE,
            C,
            GROUP_OUTPUT,
            "keys.escape",
            &["Esc"],
            Cx::CAPTURE,
        ),
    ];

    let annotate = [
        act(
            cs::UNDO,
            C,
            GROUP_ANNOTATE,
            "action.undo",
            &["Ctrl+Z"],
            GESTURE,
        )
        .with_legacy(|s| s.undo_hotkey.as_str(), |s, v| s.undo_hotkey = v),
        act(
            cs::REDO,
            C,
            GROUP_ANNOTATE,
            "action.redo",
            &["Ctrl+Y"],
            GESTURE,
        )
        .with_legacy(|s| s.redo_hotkey.as_str(), |s, v| s.redo_hotkey = v),
        act(
            cs::CLEAR_ALL,
            C,
            GROUP_ANNOTATE,
            "action.clearAll",
            &["Ctrl+Shift+Z"],
            Cx::EDITING,
        )
        .with_legacy(
            |s| s.clear_all_hotkey.as_str(),
            |s, v| s.clear_all_hotkey = v,
        ),
        act(
            cs::DELETE,
            C,
            GROUP_ANNOTATE,
            "keys.deleteSelected",
            &["Delete"],
            Cx::EDITING,
        ),
        act(
            cs::COPY_ANNOTATION,
            C,
            GROUP_ANNOTATE,
            "keys.copyAnnotation",
            &["Ctrl+Shift+C"],
            Cx::EDITING,
        ),
        act(
            cs::PASTE_ANNOTATION,
            C,
            GROUP_ANNOTATE,
            "keys.pasteAnnotation",
            &["Ctrl+Shift+V"],
            Cx::EDITING,
        ),
        act(
            cs::PEN_SIZE_DOWN,
            C,
            GROUP_ANNOTATE,
            "keys.penThinner",
            &["1", "["],
            Cx::EDITING,
        ),
        act(
            cs::PEN_SIZE_UP,
            C,
            GROUP_ANNOTATE,
            "keys.penThicker",
            &["2", "]"],
            Cx::EDITING,
        ),
        act(
            cs::NUMBER_DOWN,
            C,
            GROUP_ANNOTATE,
            "keys.numberDown",
            &["-"],
            Cx::EDITING,
        ),
        act(
            cs::NUMBER_UP,
            C,
            GROUP_ANNOTATE,
            "keys.numberUp",
            &["+", "="],
            Cx::EDITING,
        ),
        act(
            cs::PICK_COLOR,
            C,
            GROUP_ANNOTATE,
            "keys.pickColor",
            &["Alt+C"],
            Cx::EDITING,
        ),
        act(
            cs::TOOL_VARIANT,
            C,
            GROUP_ANNOTATE,
            "keys.toolVariant",
            &["Tab"],
            Cx::EDITING,
        ),
        act(
            cs::NEXT_TOOL,
            C,
            GROUP_ANNOTATE,
            "keys.nextTool",
            &["Ctrl+Tab"],
            Cx::EDITING,
        ),
        act(
            cs::PREVIOUS_TOOL,
            C,
            GROUP_ANNOTATE,
            "keys.previousTool",
            &["Ctrl+Shift+Tab"],
            Cx::EDITING,
        ),
    ];

    let loupe = [
        act(
            cs::COPY_COLOR,
            C,
            GROUP_LOUPE,
            "keys.copyColor",
            &["C"],
            Cx::CAPTURE,
        ),
        act(
            cs::COLOR_FORMAT,
            C,
            GROUP_LOUPE,
            "keys.colorFormat",
            &["Shift"],
            Cx::IDLE,
        ),
    ];

    let snip = [
        act(
            cs::TOGGLE_CURSOR,
            C,
            GROUP_SNIP,
            "keys.toggleCursor",
            &["`", "!"],
            Cx::IDLE,
        ),
        act(
            cs::PREVIOUS_REGION,
            C,
            GROUP_SNIP,
            "keys.previousRegion",
            &["R"],
            Cx::IDLE,
        ),
        act(
            cs::NEXT_REGION,
            C,
            GROUP_SNIP,
            "keys.nextRegion",
            &["Shift+R"],
            Cx::IDLE,
        ),
        act(
            cs::HISTORY_PREVIOUS,
            C,
            GROUP_SNIP,
            "keys.historyPrevious",
            &[","],
            Cx::IDLE,
        ),
        act(
            cs::HISTORY_NEXT,
            C,
            GROUP_SNIP,
            "keys.historyNext",
            &["."],
            Cx::IDLE,
        ),
        act(
            cs::REFRESH,
            C,
            GROUP_SNIP,
            "keys.refresh",
            &["F5"],
            Cx::IDLE,
        ),
    ];

    select
        .into_iter()
        .chain(nudges)
        .chain(moves)
        .chain(grows)
        .chain(shrinks)
        .chain(output)
        .chain(annotate)
        .chain(tool_actions())
        .chain(loupe)
        .chain(snip)
        .collect()
}

/// Snipaste's Ctrl+1..9 and Ctrl+0 ([`SNIPASTE_LAYOUT`]), plus its letters T / B / M / E.
fn tool_actions() -> Vec<ShortcutAction> {
    capture_shortcuts::TOOLS
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let digit = (i + 1) % 10; // Ctrl+1 .. Ctrl+9, then Ctrl+0
            let tool = SNIPASTE_LAYOUT[digit];
            let ctrl_digit = format!("Ctrl+{digit}");
            let keys = match tool_letter(tool) {
                Some(letter) => vec![letter.to_owned(), ctrl_digit],
                None => vec![ctrl_digit],
            };
            ShortcutAction::new(
                id,
                ShortcutArea::Capture,
                GROUP_TOOLS,
                tool_label(tool),
                keys,
                ShortcutContexts::EDITING,
            )
            .with_tool(tool)
        })
        .collect()
}

fn tool_label(tool: ToolKind) -> &'static str {
    match tool {
        ToolKind::Shape => "tool.shape",
        ToolKind::Line => "tool.line",
        ToolKind::MarkerPen => "tool.marker",
        ToolKind::Highlighter => "tool.highlighter",
        ToolKind::Blur => "tool.blur",
        ToolKind::Text => "tool.text",
        ToolKind::Number => "tool.number",
        ToolKind::Magnify => "tool.magnify",
        ToolKind::Eraser => "tool.eraser",
        ToolKind::Sticker => "tool.sticker",
        // Not in Snipaste's layout, so it never gets an action.
        ToolKind::None => "",
    }
}

fn tool_letter(tool: ToolKind) -> Option<&'static str> {
    match tool {
        ToolKind::MarkerPen => Some("B"),
        ToolKind::Blur => Some("M"),
        ToolKind::Text => Some("T"),
        ToolKind::Eraser => Some("E"),
        _ => None,
    }
}

fn pins() -> Vec<ShortcutAction> {
    use pin_shortcuts as ps;
    const P: ShortcutArea = ShortcutArea::Pin;
    const PIN: ShortcutContexts = ShortcutContexts::PIN;

    let head = [
        act(
            ps::CLOSE,
            P,
            GROUP_PIN,
            "pin.close",
            &["Esc", "Ctrl+W"],
            PIN,
        ),
        act(
            ps::DESTROY,
            P,
            GROUP_PIN,
            "pin.destroy",
            &["Shift+Esc"],
            PIN,
        ),
        act(ps::MENU, P, GROUP_PIN, "keys.pinMenu", &["Apps"], PIN),
        act(
            ps::SETTINGS,
            P,
            GROUP_PIN,
            "keys.openSettings",
            &["Ctrl+Shift+P"],
            PIN,
        ),
        act(
            ps::SELECT_ALL,
            P,
            GROUP_PIN,
            "keys.selectAllPins",
            &["Ctrl+A"],
            PIN,
        ),
    ];
    let moves = directional(ps::MOVES, P, GROUP_PIN, "keys.movePin", PIN, |d| {
        KeyChord::new(d.arrow_key, ModifierKeys::NONE)
    });
    let nudges = directional(ps::NUDGES, P, GROUP_PIN, "keys.nudgeCursor", PIN, |d| {
        KeyChord::new(d.wasd, ModifierKeys::NONE)
    });

    let view = [
        act(
            ps::ROTATE_CLOCKWISE,
            P,
            GROUP_PIN_VIEW,
            "pin.rotateCw",
            &["1"],
            PIN,
        ),
        act(
            ps::ROTATE_COUNTER_CLOCKWISE,
            P,
            GROUP_PIN_VIEW,
            "pin.rotateCcw",
            &["2"],
            PIN,
        ),
        act(
            ps::FLIP_HORIZONTAL,
            P,
            GROUP_PIN_VIEW,
            "pin.flipH",
            &["3"],
            PIN,
        ),
        act(
            ps::FLIP_VERTICAL,
            P,
            GROUP_PIN_VIEW,
            "pin.flipV",
            &["4"],
            PIN,
        ),
        act(
            ps::GRAYSCALE,
            P,
            GROUP_PIN_VIEW,
            "pin.grayscale",
            &["5"],
            PIN,
        ),
        act(ps::INVERT, P, GROUP_PIN_VIEW, "pin.invert", &["6"], PIN),
        act(
            ps::ZOOM_IN,
            P,
            GROUP_PIN_VIEW,
            "keys.zoomIn",
            &["+", "="],
            PIN,
        ),
        act(ps::ZOOM_OUT, P, GROUP_PIN_VIEW, "keys.zoomOut", &["-"], PIN),
        act(
            ps::OPACITY_UP,
            P,
            GROUP_PIN_VIEW,
            "pin.opacityUp",
            &["Ctrl++", "Ctrl+="],
            PIN,
        ),
        act(
            ps::OPACITY_DOWN,
            P,
            GROUP_PIN_VIEW,
            "pin.opacityDown",
            &["Ctrl+-"],
            PIN,
        ),
    ];

    let output = [
        act(
            ps::COPY,
            P,
            GROUP_PIN_OUTPUT,
            "pin.copy",
            &["Ctrl+C", "Ctrl+Insert"],
            PIN,
        )
        .with_legacy_get(|s| s.copy_hotkey.as_str()),
        act(
            ps::COPY_AS_FILE,
            P,
            GROUP_PIN_OUTPUT,
            "pin.copyFile",
            &["Ctrl+Alt+C"],
            PIN,
        ),
        act(ps::SAVE, P, GROUP_PIN_OUTPUT, "pin.save", &["Ctrl+S"], PIN)
            .with_legacy_get(|s| s.save_hotkey.as_str()),
        act(
            ps::QUICK_SAVE,
            P,
            GROUP_PIN_OUTPUT,
            "pin.quickSave",
            &["Ctrl+Shift+S"],
            PIN,
        )
        .with_legacy_get(|s| s.quick_save_hotkey.as_str()),
        act(
            ps::PRINT,
            P,
            GROUP_PIN_OUTPUT,
            "pin.print",
            &["Ctrl+P"],
            PIN,
        )
        .with_legacy_get(|s| s.print_hotkey.as_str()),
        act(
            ps::PASTE,
            P,
            GROUP_PIN_OUTPUT,
            "pin.paste",
            &["Ctrl+V"],
            PIN,
        ),
        act(
            ps::COPY_TEXT,
            P,
            GROUP_PIN_OUTPUT,
            "pin.copyText",
            &["Ctrl+Shift+C"],
            PIN,
        ),
    ];

    let loupe = [
        act(
            ps::LOUPE,
            P,
            GROUP_PIN_LOUPE,
            "keys.pinLoupe",
            &["Alt"],
            PIN,
        ),
        act(
            ps::COPY_COLOR,
            P,
            GROUP_PIN_LOUPE,
            "keys.copyColor",
            &["C"],
            PIN,
        ),
        act(
            ps::COLOR_FORMAT,
            P,
            GROUP_PIN_LOUPE,
            "keys.colorFormat",
            &["Shift"],
            PIN,
        ),
    ];

    head.into_iter()
        .chain(moves)
        .chain(nudges)
        .chain(view)
        .chain(output)
        .chain(loupe)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contexts_combine_like_the_csharp_flags() {
        assert_eq!(ShortcutContexts::IDLE.bits(), 5);
        assert_eq!(ShortcutContexts::CAPTURE.bits(), 15);
        assert!(ShortcutContexts::CAPTURE.contains(ShortcutContexts::EDITING_DRAG));
        assert!(!ShortcutContexts::CAPTURE.intersects(ShortcutContexts::PIN));
        assert_eq!(
            format!("{:?}", ShortcutContexts::IDLE),
            "Selecting | Editing"
        );
    }

    #[test]
    fn the_table_lists_the_capture_then_the_pins() {
        let actions = all();

        assert_eq!(
            actions.first().map(|a| a.id),
            Some(capture_shortcuts::DETECT_MODE)
        );
        assert_eq!(
            actions.last().map(|a| a.id),
            Some(pin_shortcuts::COLOR_FORMAT)
        );
        let first_pin = actions.iter().position(|a| a.area == ShortcutArea::Pin);
        assert!(
            first_pin.is_some_and(|p| actions[p..].iter().all(|a| a.area == ShortcutArea::Pin))
        );
    }

    #[test]
    fn by_id_finds_every_action_and_nothing_else() {
        assert!(
            all()
                .iter()
                .all(|a| by_id(a.id).is_some_and(|b| b.id == a.id))
        );
        assert!(by_id("capture.noSuchThing").is_none());
    }

    #[test]
    fn the_legacy_setters_write_what_the_getters_read() {
        let mut settings = AppSettings::default();
        for action in all() {
            if let (Some(get), Some(set)) = (action.legacy_get, action.legacy_set) {
                set(&mut settings, format!("Ctrl+F{}", action.id.len()));

                assert_eq!(get(&settings), format!("Ctrl+F{}", action.id.len()));
            }
        }
    }
}
