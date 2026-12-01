//! What a key press, a typed character or a modifier tap does in the capture overlay
//! (C# `Capture/OverlayKeyRouter.cs`).

use crate::editor::tool_kind::ToolKind;
use crate::editor::tool_shortcuts;
use crate::input::key::{Key, ModifierKeys};
use crate::input::key_chord::{COMMAND_MODIFIERS, single_char};
use crate::input::shortcut_key::{KeyInput, ShortcutKey, ShortcutKeyKind};
use crate::settings::shortcut_actions::{ShortcutAction, by_id, capture_shortcuts as cs};
use crate::settings::shortcut_map::ShortcutMap;

/// The capture overlay's two phases: framing a region, then annotating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OverlayPhase {
    #[default]
    Selecting,
    Editing,
}

/// What a key press in the capture overlay does. The keys are the user's ([`ShortcutMap`]);
/// the comments give Snipaste's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OverlayCommand {
    /// No binding: the key is left unhandled.
    #[default]
    None,
    /// Deliberately left to the focused control (the text box, the font list).
    PassThrough,

    // ---- Esc chain / text box
    /// Esc or Enter while typing ends the text edit.
    CommitText,
    /// Esc during a magnifier framed-source drag.
    CancelFramedDrag,
    /// Esc with an annotation selected.
    Deselect,
    /// Esc while editing: leave, asking first when that setting is on.
    ConfirmClose,
    /// Esc while selecting: leave at once.
    Close,

    // ---- Loupe (pixel magnifier)
    /// C.
    CopyLoupeColor,
    /// Shift tap.
    CycleLoupeFormat,

    // ---- Selecting phase
    /// Tab: UI element / window detection.
    ToggleDetectMode,
    /// Ctrl+A: active screen, then all screens.
    CycleScreenArea,
    /// W/A/S/D, and the arrows before a region is chosen.
    NudgeCursor,
    /// Space: take the detected area.
    AcceptDetected,
    /// Space held mid-drag: move the area instead of resizing it.
    HoldToMove,
    /// Alt tap.
    ToggleGuideLines,

    // ---- Region (editing phase)
    /// Arrows.
    MoveRegion,
    /// Ctrl+arrows.
    GrowRegion,
    /// Shift+arrows.
    ShrinkRegion,

    // ---- Outputs
    /// The Copy gesture, or Ctrl+Insert.
    Copy,
    Save,
    QuickSave,
    /// Ctrl+T.
    Pin,
    /// Ctrl+P.
    Print,
    /// Ctrl+Alt+C.
    CopyAsFile,
    /// V.
    CopySize,
    /// Enter outside a text box.
    RunEnterAction,
    /// Space.
    ToggleToolbar,

    // ---- Annotations
    Undo,
    Redo,
    /// Ctrl+Shift+Z.
    ClearAll,
    /// Delete.
    DeleteSelected,
    /// Arrows with an annotation selected.
    MoveAnnotation,
    /// T / B / M / E, Ctrl+1..9, Ctrl+0: the tool of the action.
    SelectTool,
    /// Ctrl+Tab.
    NextTool,
    /// Ctrl+Shift+Tab.
    PreviousTool,
    /// Tab: rectangle/ellipse, line/arrow.
    ToggleToolVariant,
    /// 1, [.
    PenSizeDown,
    /// 2, ].
    PenSizeUp,
    /// Alt+C.
    PickColor,
    /// - (number tool).
    NumberDown,
    /// + (number tool).
    NumberUp,
    /// Ctrl+Shift+C.
    CopyAnnotation,
    /// Ctrl+Shift+V.
    PasteAnnotation,
    /// Esc or Enter while clicking out a line strip.
    FinishLineStrip,

    // ---- Snip context
    /// ` or !.
    ToggleCursor,
    /// R.
    PreviousRegion,
    /// Shift+R.
    NextRegion,
    /// ,
    HistoryPrevious,
    /// .
    HistoryNext,
    /// F5.
    RefreshScreenshot,
}

/// Everything about the overlay's state that decides what a key does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OverlayKeyContext {
    pub phase: OverlayPhase,
    /// The effective key ([`crate::input::key_input_normalizer`]).
    pub key: Key,
    pub modifiers: ModifierKeys,
    /// What the key types on the current layout with no modifier held, or `None`. Only a
    /// character bound with Ctrl, Alt or Win is matched by it; a plain one waits for the
    /// character typed ([`OverlayKeyRouter::route_text`]), so Shift+, is not ",".
    pub text: Option<String>,
    /// A keyboard auto-repeat of a held key.
    pub is_repeat: bool,
    /// The key arrived as ImeProcessed: an IME composition owns it.
    pub ime_processed: bool,
    /// A text annotation is being typed.
    pub text_box_active: bool,
    /// The key already went through the text box, which left it unhandled.
    pub text_box_declined: bool,
    /// The toolbar's font list is open and navigating its items.
    pub drop_down_open: bool,
    pub loupe_visible: bool,
    /// An annotation is selected.
    pub has_selection: bool,
    /// A magnifier's framed source is being moved or resized.
    pub framed_source_dragging: bool,
    /// The left button is held: framing the area, resizing or moving it, drawing.
    pub dragging: bool,
    /// Selecting: hovering has a window or UI element highlighted.
    pub has_detected_area: bool,
    /// Editing: the active annotation tool (None: moving the region).
    pub tool: ToolKind,
    /// Editing: the line tool is clicking out a strip.
    pub line_strip_active: bool,
}

/// A routed key: the command, and the action whose key it was (`None` for the fixed text-box
/// keys). The action tells a directional command its direction
/// ([`ShortcutAction::canonical`]) and [`OverlayCommand::SelectTool`] its tool.
#[derive(Debug, Clone, Copy)]
pub struct OverlayRoute {
    pub command: OverlayCommand,
    pub action: Option<&'static ShortcutAction>,
}

impl OverlayRoute {
    pub const NOTHING: OverlayRoute = OverlayRoute::fixed(OverlayCommand::None);
    pub const PASS: OverlayRoute = OverlayRoute::fixed(OverlayCommand::PassThrough);

    /// A command no action's key gave (the text box's own keys).
    const fn fixed(command: OverlayCommand) -> OverlayRoute {
        OverlayRoute {
            command,
            action: None,
        }
    }

    /// `command`, run by a key of the action `id`.
    fn of(command: OverlayCommand, id: &str) -> OverlayRoute {
        OverlayRoute {
            command,
            action: by_id(id),
        }
    }
}

/// Two routes are equal when they run the same command for the same action (by id).
impl PartialEq for OverlayRoute {
    fn eq(&self, other: &OverlayRoute) -> bool {
        self.command == other.command && self.action.map(|a| a.id) == other.action.map(|a| a.id)
    }
}

impl Eq for OverlayRoute {}

/// The gestures that act on the result, tried first while annotating and the only keys that
/// still run while a text box is typed in (when they hold Ctrl, Alt or Win). QuickSave before
/// Save, so a binding that extends Save's is never shadowed; the destructive ClearAll after
/// Undo/Redo, so it loses a tie.
const GESTURES: [(&str, OverlayCommand); 8] = [
    (cs::QUICK_SAVE, OverlayCommand::QuickSave),
    (cs::UNDO, OverlayCommand::Undo),
    (cs::REDO, OverlayCommand::Redo),
    (cs::COPY, OverlayCommand::Copy),
    (cs::SAVE, OverlayCommand::Save),
    (cs::PIN, OverlayCommand::Pin),
    (cs::PRINT, OverlayCommand::Print),
    (cs::CLEAR_ALL, OverlayCommand::ClearAll),
];

/// The other output keys: Enter runs the configurable Enter action, V copies the area's size
/// and Ctrl+Alt+C copies the capture as a file.
const OUTPUTS: [(&str, OverlayCommand); 3] = [
    (cs::ENTER_ACTION, OverlayCommand::RunEnterAction),
    (cs::COPY_SIZE, OverlayCommand::CopySize),
    (cs::COPY_AS_FILE, OverlayCommand::CopyAsFile),
];

/// The snip context's keys, in either phase once the button is up: R steps back through the
/// areas of earlier snips and Shift+R the other way, the backtick or ! shows or hides the
/// captured pointer, comma and period step through the snip history, and F5 (held: again and
/// again) captures the screen afresh.
const SNIP: [(&str, OverlayCommand); 6] = [
    (cs::PREVIOUS_REGION, OverlayCommand::PreviousRegion),
    (cs::NEXT_REGION, OverlayCommand::NextRegion),
    (cs::REFRESH, OverlayCommand::RefreshScreenshot),
    (cs::TOGGLE_CURSOR, OverlayCommand::ToggleCursor),
    (cs::HISTORY_PREVIOUS, OverlayCommand::HistoryPrevious),
    (cs::HISTORY_NEXT, OverlayCommand::HistoryNext),
];

/// The width and tool-cycling keys, tried after the tool, variant and number keys.
const TOOL_STEPS: [(&str, OverlayCommand); 4] = [
    (cs::PEN_SIZE_DOWN, OverlayCommand::PenSizeDown),
    (cs::PEN_SIZE_UP, OverlayCommand::PenSizeUp),
    (cs::NEXT_TOOL, OverlayCommand::NextTool),
    (cs::PREVIOUS_TOOL, OverlayCommand::PreviousTool),
];

/// The number marker's keys, with that tool only.
const NUMBER_STEPS: [(&str, OverlayCommand); 2] = [
    (cs::NUMBER_UP, OverlayCommand::NumberUp),
    (cs::NUMBER_DOWN, OverlayCommand::NumberDown),
];

/// The selecting phase's keys that wait until the button is up.
const SELECTING_KEYS: [(&str, OverlayCommand); 3] = [
    (cs::DETECT_MODE, OverlayCommand::ToggleDetectMode),
    (cs::SCREEN_AREA, OverlayCommand::CycleScreenArea),
    (cs::GUIDE_LINES, OverlayCommand::ToggleGuideLines),
];

/// Maps a key press, a typed character or a modifier tap in the capture overlay to an
/// [`OverlayCommand`], by the keys the user gave each action ([`ShortcutMap`], Snipaste's by
/// default). Pure, so the precedence rules are unit tested; the window builds the context from
/// its state and runs the result. Only the text box's own keys are fixed: Esc and Enter end the
/// edit, Shift+Enter is a new line.
///
/// A cheap view over the map: build one per key event (`OverlayKeyRouter::new(&keys)`).
#[derive(Debug, Clone, Copy)]
pub struct OverlayKeyRouter<'a> {
    keys: &'a ShortcutMap,
}

impl<'a> OverlayKeyRouter<'a> {
    pub fn new(keys: &'a ShortcutMap) -> Self {
        Self { keys }
    }

    pub fn route(&self, ctx: &OverlayKeyContext) -> OverlayCommand {
        self.resolve_key(ctx).command
    }

    /// A modifier pressed and released on its own ([`crate::input::modifier_tap_tracker`]).
    pub fn route_tap(&self, tapped: ModifierKeys, ctx: &OverlayKeyContext) -> OverlayCommand {
        self.resolve_tap(tapped, ctx).command
    }

    /// A typed character (TextInput), for the keys whose place depends on the keyboard layout,
    /// whatever modifiers typed them (Shift, or AltGr on many European layouts). Only
    /// characters no key-down claimed arrive here.
    pub fn route_text(&self, text: &str, ctx: &OverlayKeyContext) -> OverlayCommand {
        self.resolve_text(text, ctx).command
    }

    pub fn resolve_key(&self, ctx: &OverlayKeyContext) -> OverlayRoute {
        if ctx.drop_down_open {
            return OverlayRoute::PASS;
        }
        let layout_text = ctx
            .text
            .as_deref()
            .filter(|_| ctx.modifiers.intersects(COMMAND_MODIFIERS));
        let input = KeyInput::press_with_layout_text(ctx.key, ctx.modifiers, layout_text);
        if ctx.text_box_active {
            self.route_while_typing(ctx, &input)
        } else {
            self.decide(ctx, &input).unwrap_or(OverlayRoute::NOTHING)
        }
    }

    pub fn resolve_tap(&self, tapped: ModifierKeys, ctx: &OverlayKeyContext) -> OverlayRoute {
        if ctx.drop_down_open || ctx.text_box_active {
            return OverlayRoute::NOTHING;
        }
        self.decide(ctx, &KeyInput::tapped(tapped))
            .unwrap_or(OverlayRoute::NOTHING)
    }

    pub fn resolve_text(&self, text: &str, ctx: &OverlayKeyContext) -> OverlayRoute {
        if ctx.drop_down_open || ctx.text_box_active {
            return OverlayRoute::PASS;
        }
        self.decide(ctx, &KeyInput::typed(text))
            .unwrap_or(OverlayRoute::NOTHING)
    }

    /// Whether releasing `key` (which types `layout_text` unshifted) lets go of one of `ids`'
    /// keys: the hold-to-move key, or a move key whose held moves become one undo step.
    pub fn releases(&self, ids: &[&str], key: Key, layout_text: Option<&str>) -> bool {
        let released_char = layout_text.and_then(single_char);
        ids.iter().any(|id| {
            self.keys.for_id(id).iter().any(|k| match k.kind() {
                ShortcutKeyKind::Chord => k.key() == key,
                ShortcutKeyKind::Character => released_char == Some(k.character()),
                ShortcutKeyKind::Tap => false,
            })
        })
    }

    fn decide(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> Option<OverlayRoute> {
        if self.has_with_any_modifiers(cs::ESCAPE, Key::Escape, input) {
            return Some(OverlayRoute::of(escape(ctx), cs::ESCAPE));
        }
        if ctx.loupe_visible && self.has(cs::COPY_COLOR, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::CopyLoupeColor,
                cs::COPY_COLOR,
            ));
        }
        if ctx.loupe_visible && self.has(cs::COLOR_FORMAT, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::CycleLoupeFormat,
                cs::COLOR_FORMAT,
            ));
        }
        match ctx.phase {
            OverlayPhase::Editing => self.decide_editing(ctx, input),
            OverlayPhase::Selecting => self.decide_selecting(ctx, input),
        }
    }

    /// Framing the area. Space takes the detected area, or mid-drag holds the area to move
    /// it; Tab, Ctrl+A, the guide lines and the snip context's keys wait until the button is
    /// up; W/A/S/D and the arrows nudge the cursor, which a drag follows.
    fn decide_selecting(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> Option<OverlayRoute> {
        if ctx.dragging && self.has_while_dragging(cs::HOLD_TO_MOVE, ctx, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::HoldToMove,
                cs::HOLD_TO_MOVE,
            ));
        }
        if !ctx.dragging && ctx.has_detected_area && self.has(cs::ACCEPT_DETECTED, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::AcceptDetected,
                cs::ACCEPT_DETECTED,
            ));
        }
        let cursor_keys = cs::NUDGES.iter().chain(&cs::MOVES);
        if let Some(nudge) = self.first_while_dragging(cursor_keys, ctx, input) {
            return Some(OverlayRoute {
                command: OverlayCommand::NudgeCursor,
                action: Some(nudge),
            });
        }
        if ctx.dragging {
            return None;
        }

        self.first_of(&SELECTING_KEYS, input)
            .or_else(|| self.first_of(&SNIP, input))
    }

    /// Annotating: the gestures first, so one the user bound to another action's key wins;
    /// only W/A/S/D, Space and the gestures work while the left button is held.
    fn decide_editing(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> Option<OverlayRoute> {
        // Enter ends a line strip (as Esc does) before anything else it could mean.
        if ctx.line_strip_active && self.has(cs::ENTER_ACTION, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::FinishLineStrip,
                cs::ENTER_ACTION,
            ));
        }
        if ctx.has_selection && self.has_with_any_modifiers(cs::DELETE, Key::Delete, input) {
            return Some(OverlayRoute::of(OverlayCommand::DeleteSelected, cs::DELETE));
        }
        if let Some(gesture) = self.decide_gesture(ctx, input, false) {
            return Some(gesture);
        }

        if ctx.dragging && self.has_while_dragging(cs::HOLD_TO_MOVE, ctx, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::HoldToMove,
                cs::HOLD_TO_MOVE,
            ));
        }
        if !ctx.dragging && self.has(cs::TOGGLE_TOOLBAR, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::ToggleToolbar,
                cs::TOGGLE_TOOLBAR,
            ));
        }
        if !ctx.dragging && self.has(cs::SCREEN_AREA, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::CycleScreenArea,
                cs::SCREEN_AREA,
            ));
        }
        if let Some(nudge) = self.first_while_dragging(&cs::NUDGES, ctx, input) {
            return Some(OverlayRoute {
                command: OverlayCommand::NudgeCursor,
                action: Some(nudge),
            });
        }
        if ctx.dragging {
            return None;
        }

        self.decide_region(ctx, input)
            .or_else(|| self.decide_tool(ctx, input))
            .or_else(|| self.first_of(&OUTPUTS, input))
            .or_else(|| self.first_of(&SNIP, input))
    }

    /// The arrows adjust the chosen region a pixel at a time (RegionNudge): the move keys move
    /// it, or the selected annotation when there is one; the grow and shrink keys change the
    /// region on their side, whatever is selected or whichever tool is active.
    fn decide_region(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> Option<OverlayRoute> {
        let move_command = if ctx.has_selection {
            OverlayCommand::MoveAnnotation
        } else {
            OverlayCommand::MoveRegion
        };
        [
            (&cs::MOVES, move_command),
            (&cs::GROWS, OverlayCommand::GrowRegion),
            (&cs::SHRINKS, OverlayCommand::ShrinkRegion),
        ]
        .into_iter()
        .find_map(|(ids, command)| {
            self.first(ids, input).map(|action| OverlayRoute {
                command,
                action: Some(action),
            })
        })
    }

    /// The annotation tool keys ([`tool_shortcuts`]): a tool's keys pick it, Ctrl+Tab and
    /// Ctrl+Shift+Tab cycle, Tab flips the current tool's variant (otherwise it still moves the
    /// focus), 1/2 and [/] step the width, + and - the number marker's next number (with that
    /// tool), Alt+C picks the colour under the cursor, and Ctrl+Shift+C / Ctrl+Shift+V copy the
    /// selected annotation and paste a copy of it.
    fn decide_tool(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> Option<OverlayRoute> {
        if let Some(tool) = self.first(&cs::TOOLS, input) {
            return Some(OverlayRoute {
                command: OverlayCommand::SelectTool,
                action: Some(tool),
            });
        }
        if tool_shortcuts::has_variant(ctx.tool) && self.has(cs::TOOL_VARIANT, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::ToggleToolVariant,
                cs::TOOL_VARIANT,
            ));
        }
        if ctx.tool == ToolKind::Number {
            if let Some(number) = self.first_of(&NUMBER_STEPS, input) {
                return Some(number);
            }
        }
        if let Some(step) = self.first_of(&TOOL_STEPS, input) {
            return Some(step);
        }
        if ctx.has_selection && self.has(cs::COPY_ANNOTATION, input) {
            return Some(OverlayRoute::of(
                OverlayCommand::CopyAnnotation,
                cs::COPY_ANNOTATION,
            ));
        }
        self.first_of(
            &[
                (cs::PASTE_ANNOTATION, OverlayCommand::PasteAnnotation),
                (cs::PICK_COLOR, OverlayCommand::PickColor),
            ],
            input,
        )
    }

    /// The text box sees keys first: Esc and Enter end the edit, Shift+Enter is a new line,
    /// and everything else is typing. A gesture the box then leaves unhandled (Ctrl+S, or
    /// Ctrl+Z with nothing left to undo in the box) still runs, but only by a key that holds
    /// Ctrl, Alt or Win, so a bare-letter binding can never fire mid-word.
    fn route_while_typing(&self, ctx: &OverlayKeyContext, input: &KeyInput) -> OverlayRoute {
        if ctx.ime_processed {
            return OverlayRoute::PASS; // a CJK composition owns Enter/Esc
        }

        if !ctx.text_box_declined {
            let commits = ctx.key == Key::Escape
                || (ctx.key == Key::Enter && !ctx.modifiers.contains(ModifierKeys::SHIFT));
            return if commits {
                OverlayRoute::fixed(OverlayCommand::CommitText)
            } else {
                OverlayRoute::PASS
            };
        }

        if !ctx.modifiers.intersects(COMMAND_MODIFIERS) {
            return OverlayRoute::PASS;
        }
        self.decide_gesture(ctx, input, true)
            .unwrap_or(OverlayRoute::PASS)
    }

    fn decide_gesture(
        &self,
        ctx: &OverlayKeyContext,
        input: &KeyInput,
        typing: bool,
    ) -> Option<OverlayRoute> {
        GESTURES
            .iter()
            // a drag owns the annotations
            .filter(|&&(_, command)| !(command == OverlayCommand::ClearAll && ctx.dragging))
            .find(|&&(id, _)| {
                self.keys
                    .for_id(id)
                    .iter()
                    .any(|key| key.matches(input) && (!typing || key.has_command_modifier()))
            })
            .map(|&(id, command)| OverlayRoute::of(command, id))
    }

    fn has(&self, id: &str, input: &KeyInput) -> bool {
        self.keys.matches(id, input)
    }

    /// A key bound as is, or `plain_key` with any modifiers while it is bound plain: Esc and
    /// Delete always worked with Shift still down from a Shift+drag.
    fn has_with_any_modifiers(&self, id: &str, plain_key: Key, input: &KeyInput) -> bool {
        self.has(id, input)
            || (input.key == plain_key
                && self
                    .keys
                    .for_id(id)
                    .contains(&ShortcutKey::chord(plain_key, ModifierKeys::NONE)))
    }

    /// A key bound as is, or, mid-drag, with Shift added (a Shift+drag square can be
    /// fine-tuned with W/A/S/D, and moved with Space).
    fn has_while_dragging(&self, id: &str, ctx: &OverlayKeyContext, input: &KeyInput) -> bool {
        self.has(id, input)
            || (ctx.dragging
                && input.modifiers.contains(ModifierKeys::SHIFT)
                && self.has(
                    id,
                    &KeyInput {
                        modifiers: input.modifiers.without(ModifierKeys::SHIFT),
                        ..input.clone()
                    },
                ))
    }

    /// The action of the first of `ids` the key is.
    fn first<'i>(
        &self,
        ids: impl IntoIterator<Item = &'i &'static str>,
        input: &KeyInput,
    ) -> Option<&'static ShortcutAction> {
        ids.into_iter()
            .find(|id| self.has(id, input))
            .and_then(|id| by_id(id))
    }

    /// The first of the cursor-nudging `ids` the key is, Shift allowed mid-drag.
    fn first_while_dragging<'i>(
        &self,
        ids: impl IntoIterator<Item = &'i &'static str>,
        ctx: &OverlayKeyContext,
        input: &KeyInput,
    ) -> Option<&'static ShortcutAction> {
        ids.into_iter()
            .find(|id| self.has_while_dragging(id, ctx, input))
            .and_then(|id| by_id(id))
    }

    /// The command of the first action of `table` the key is.
    fn first_of(&self, table: &[(&str, OverlayCommand)], input: &KeyInput) -> Option<OverlayRoute> {
        table
            .iter()
            .find(|&&(id, _)| self.has(id, input))
            .map(|&(id, command)| OverlayRoute::of(command, id))
    }
}

/// Snipaste-style: cancel a framed-source drag, then finish a line strip, then clear the
/// selection, then leave the capture (confirming when editing), with no reselect step.
/// Selecting leaves at once. The drag goes first because it owns the mouse and Deselect hides
/// its handles, so it would otherwise keep resizing invisibly.
fn escape(ctx: &OverlayKeyContext) -> OverlayCommand {
    if ctx.phase == OverlayPhase::Selecting {
        OverlayCommand::Close
    } else if ctx.framed_source_dragging {
        OverlayCommand::CancelFramedDrag
    } else if ctx.line_strip_active {
        OverlayCommand::FinishLineStrip
    } else if ctx.has_selection {
        OverlayCommand::Deselect
    } else {
        OverlayCommand::ConfirmClose
    }
}

#[cfg(test)]
mod tests;
