//! A pin's right-click menu (C# `PinWindow.cs`, menu): the outputs, the view commands with
//! their toggles ticked, the reset, the thumbnail, closing on a double-click, the settings,
//! closing and destroying. Each row shows the keys that do the same, read from the
//! settings per opening, so a key changed there shows at once. The menu loop is modal, so
//! it runs from the app's command handling ([`super::PinTask::Menu`]).

use screenpaste_core::output::closed_pin_history::PinCloseKind;
use screenpaste_core::output::pin_double_click_action::PinDoubleClickAction;
use screenpaste_core::output::pin_key_router::{PinCommand, PinKeyContext};
use screenpaste_core::output::pin_transform_state::PinTransformState;
use screenpaste_core::settings::loc;
use screenpaste_core::settings::shortcut_actions::pin_shortcuts as ps;
use screenpaste_core::settings::shortcut_map::ShortcutMap;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    PostMessageW, SetForegroundWindow, TPM_CENTERALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, TPM_VCENTERALIGN, TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR};

use super::tasks::PinTask;
use super::{Pin, manager};
use crate::app::{self, AppCommand};
use crate::win::screen;

/// What a menu row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuAction {
    Command(PinCommand),
    /// 100% size and opacity, for every pin picked with this one.
    Reset,
    Thumbnail,
    ToggleDoubleClickClose,
}

/// One row: the label, the keys that do the same, and whether it is ticked or usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MenuEntry {
    label: String,
    keys: String,
    checked: bool,
    enabled: bool,
    action: MenuAction,
}

/// Where the menu opens: at the pointer (top-left there), or centred on a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuPlacement {
    Pointer(i32, i32),
    Centred(i32, i32),
}

/// The menu's rows, `None` for a separator; `keys` gives each action's key text.
pub(super) fn entries(
    state: &PinTransformState,
    has_text: bool,
    thumbnail: bool,
    double_click_closes: bool,
    keys: &dyn Fn(&str) -> String,
) -> Vec<Option<MenuEntry>> {
    let command = |label_key: &str, id: &str, command: PinCommand| MenuEntry {
        label: loc::t(label_key),
        keys: keys(id),
        checked: false,
        enabled: true,
        action: MenuAction::Command(command),
    };
    let mut rows = vec![
        Some(command("pin.copy", ps::COPY, PinCommand::Copy)),
        Some(command(
            "pin.copyFile",
            ps::COPY_AS_FILE,
            PinCommand::CopyAsFile,
        )),
    ];
    if has_text {
        rows.push(Some(command(
            "pin.copyText",
            ps::COPY_TEXT,
            PinCommand::CopyText,
        )));
    }
    rows.extend([
        Some(command("pin.save", ps::SAVE, PinCommand::Save)),
        Some(command(
            "pin.quickSave",
            ps::QUICK_SAVE,
            PinCommand::QuickSave,
        )),
        Some(command("pin.print", ps::PRINT, PinCommand::Print)),
        Some(command("pin.paste", ps::PASTE, PinCommand::PasteClipboard)),
        None,
        Some(command(
            "pin.rotateCw",
            ps::ROTATE_CLOCKWISE,
            PinCommand::RotateClockwise,
        )),
        Some(command(
            "pin.rotateCcw",
            ps::ROTATE_COUNTER_CLOCKWISE,
            PinCommand::RotateCounterClockwise,
        )),
        Some(command(
            "pin.flipH",
            ps::FLIP_HORIZONTAL,
            PinCommand::FlipHorizontal,
        )),
        Some(command(
            "pin.flipV",
            ps::FLIP_VERTICAL,
            PinCommand::FlipVertical,
        )),
        Some(MenuEntry {
            checked: state.grayscale(),
            ..command("pin.grayscale", ps::GRAYSCALE, PinCommand::ToggleGrayscale)
        }),
        Some(MenuEntry {
            checked: state.invert(),
            ..command("pin.invert", ps::INVERT, PinCommand::ToggleInvert)
        }),
        None,
        Some(MenuEntry {
            enabled: state.opacity() < PinTransformState::MAX_OPACITY,
            ..command("pin.opacityUp", ps::OPACITY_UP, PinCommand::OpacityUp)
        }),
        Some(MenuEntry {
            enabled: state.opacity() > PinTransformState::MIN_OPACITY,
            ..command("pin.opacityDown", ps::OPACITY_DOWN, PinCommand::OpacityDown)
        }),
        Some(MenuEntry {
            label: loc::t("pin.reset"),
            keys: loc::t("set.middleClickAction"),
            checked: false,
            enabled: !state.is_at_rest(),
            action: MenuAction::Reset,
        }),
        Some(MenuEntry {
            label: loc::t("pin.thumbnail"),
            keys: format!("Shift+{}", loc::t("set.dblClickAction")),
            checked: thumbnail,
            enabled: true,
            action: MenuAction::Thumbnail,
        }),
        None,
        Some(MenuEntry {
            label: loc::t("pin.dblClickClose"),
            keys: String::new(),
            checked: double_click_closes,
            enabled: true,
            action: MenuAction::ToggleDoubleClickClose,
        }),
        Some(command(
            "tray.settings",
            ps::SETTINGS,
            PinCommand::OpenSettings,
        )),
        Some(command("pin.close", ps::CLOSE, PinCommand::Close)),
        Some(command("pin.destroy", ps::DESTROY, PinCommand::Destroy)),
    ]);
    rows
}

/// A menu row's text: the label, then the keys in the right-aligned column (a tab).
fn row_text(entry: &MenuEntry) -> String {
    if entry.keys.is_empty() {
        entry.label.clone()
    } else {
        format!("{}\t{}", entry.label, entry.keys)
    }
}

/// Show the menu of pin `pin` and run the chosen row. Runs a modal menu loop: call it only
/// from the app's command handling.
pub(super) fn show(pin: isize, keyboard: bool) {
    let Some((rows, placement)) =
        manager::with_pin(pin, |p| (p.menu_entries(), p.menu_placement(keyboard)))
    else {
        return;
    };
    let chosen = {
        let _dialog = manager::showing_dialog();
        track(HWND(pin as *mut _), &rows, placement)
    };
    let action = chosen
        .and_then(|i| rows.get(i).cloned().flatten())
        .map(|row| row.action);
    if let Some(action) = action {
        manager::with_pin(pin, |p| p.run_menu_action(action));
    }
}

/// The menu at `placement`, owned by `owner`; the chosen row's index.
fn track(owner: HWND, rows: &[Option<MenuEntry>], placement: MenuPlacement) -> Option<usize> {
    // SAFETY: the menu is created, shown and destroyed here; every string outlives the
    // AppendMenuW call that copies it.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (i, row) in rows.iter().enumerate() {
            match row {
                None => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                Some(entry) => {
                    let mut flags = MF_STRING;
                    if entry.checked {
                        flags |= MF_CHECKED;
                    }
                    if !entry.enabled {
                        flags |= MF_GRAYED;
                    }
                    let text = HSTRING::from(row_text(entry));
                    let _ = AppendMenuW(menu, flags, i + 1, &text);
                }
            }
        }
        let (x, y, align) = match placement {
            MenuPlacement::Pointer(x, y) => (x, y, TPM_LEFTALIGN | TPM_TOPALIGN),
            MenuPlacement::Centred(x, y) => (x, y, TPM_CENTERALIGN | TPM_VCENTERALIGN),
        };
        // Without this the menu does not close when clicking elsewhere.
        let _ = SetForegroundWindow(owner);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | align,
            x,
            y,
            None,
            owner,
            None,
        );
        let _ = DestroyMenu(menu);
        // Lets the menu's owner leave its menu state (KB135788).
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        usize::try_from(chosen.0).ok()?.checked_sub(1)
    }
}

impl Pin {
    /// The Menu key, Shift+F10 or a right click: the menu, once the click is over.
    pub(super) fn open_menu(&mut self, keyboard: bool) {
        app::post(AppCommand::PinTask(PinTask::Menu {
            pin: self.key.0,
            keyboard,
        }));
    }

    fn double_click_closes(&self) -> bool {
        PinDoubleClickAction::parse(app::settings().pin_double_click_action.as_str())
            == PinDoubleClickAction::Close
    }

    fn menu_entries(&self) -> Vec<Option<MenuEntry>> {
        let keys = ShortcutMap::from_settings(&app::settings());
        entries(
            &self.state,
            self.content.source_text.is_some(),
            self.thumb.view.is_some(),
            self.double_click_closes(),
            &|id| keys.label(id),
        )
    }

    /// A right click opens the menu at the pointer; the Menu key at the pointer when it is
    /// over the pin, else over the pin's middle.
    fn menu_placement(&self, keyboard: bool) -> MenuPlacement {
        let (x, y) = screen::cursor_pos();
        let over = self.window_bounds().is_some_and(|r| r.contains(x, y));
        if !keyboard || over {
            return MenuPlacement::Pointer(x, y);
        }
        let c = self.image_rect().center();
        MenuPlacement::Centred(c.x.round() as i32, c.y.round() as i32)
    }

    fn run_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::Command(command) => {
                self.run_command(command, &PinKeyContext::default());
            }
            MenuAction::Reset => self.for_group(|p| p.apply_centered(p.state.reset())),
            MenuAction::Thumbnail => self.toggle_thumbnail(),
            MenuAction::ToggleDoubleClickClose => self.toggle_double_click_close(),
        }
    }

    /// The menu's "Close on double-click": saved at once, and no tip is needed after.
    /// Unticked it does nothing; ticked again (from nothing or the thumbnail) it closes.
    fn toggle_double_click_close(&self) {
        let next = if self.double_click_closes() {
            PinDoubleClickAction::None
        } else {
            PinDoubleClickAction::Close
        };
        app::update_settings(|s| {
            s.pin_double_click_action = next.to_token().to_owned();
            s.pin_double_click_tip_shown = true;
        });
    }
}

/// A recoverable close for every pin picked with `pin` (the double-click tip's Yes).
pub(super) fn close_group(pin: isize) {
    manager::with_pin(pin, |p| {
        p.for_group(|q| q.close_as(PinCloseKind::Recoverable))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(id: &str) -> String {
        format!("<{id}>")
    }

    fn actions(rows: &[Option<MenuEntry>]) -> Vec<Option<MenuAction>> {
        rows.iter().map(|r| r.as_ref().map(|e| e.action)).collect()
    }

    #[test]
    fn the_menu_lists_the_csharp_rows_in_order() {
        let rows = entries(&PinTransformState::IDENTITY, false, false, true, &keys);

        let expected = vec![
            Some(MenuAction::Command(PinCommand::Copy)),
            Some(MenuAction::Command(PinCommand::CopyAsFile)),
            Some(MenuAction::Command(PinCommand::Save)),
            Some(MenuAction::Command(PinCommand::QuickSave)),
            Some(MenuAction::Command(PinCommand::Print)),
            Some(MenuAction::Command(PinCommand::PasteClipboard)),
            None,
            Some(MenuAction::Command(PinCommand::RotateClockwise)),
            Some(MenuAction::Command(PinCommand::RotateCounterClockwise)),
            Some(MenuAction::Command(PinCommand::FlipHorizontal)),
            Some(MenuAction::Command(PinCommand::FlipVertical)),
            Some(MenuAction::Command(PinCommand::ToggleGrayscale)),
            Some(MenuAction::Command(PinCommand::ToggleInvert)),
            None,
            Some(MenuAction::Command(PinCommand::OpacityUp)),
            Some(MenuAction::Command(PinCommand::OpacityDown)),
            Some(MenuAction::Reset),
            Some(MenuAction::Thumbnail),
            None,
            Some(MenuAction::ToggleDoubleClickClose),
            Some(MenuAction::Command(PinCommand::OpenSettings)),
            Some(MenuAction::Command(PinCommand::Close)),
            Some(MenuAction::Command(PinCommand::Destroy)),
        ];
        assert_eq!(actions(&rows), expected);
    }

    #[test]
    fn a_text_pin_offers_its_text() {
        let rows = entries(&PinTransformState::IDENTITY, true, false, true, &keys);

        assert_eq!(
            rows[2].as_ref().map(|e| e.action),
            Some(MenuAction::Command(PinCommand::CopyText))
        );
    }

    #[test]
    fn toggles_are_ticked_and_limits_greyed() {
        let state = PinTransformState::IDENTITY.toggle_grayscale();

        let rows = entries(&state, false, true, false, &keys);
        let row = |action: MenuAction| {
            rows.iter()
                .flatten()
                .find(|e| e.action == action)
                .cloned()
                .expect("row present")
        };

        assert!(row(MenuAction::Command(PinCommand::ToggleGrayscale)).checked);
        assert!(!row(MenuAction::Command(PinCommand::ToggleInvert)).checked);
        assert!(!row(MenuAction::Command(PinCommand::OpacityUp)).enabled);
        assert!(row(MenuAction::Command(PinCommand::OpacityDown)).enabled);
        assert!(!row(MenuAction::Reset).enabled);
        assert!(row(MenuAction::Thumbnail).checked);
        assert!(!row(MenuAction::ToggleDoubleClickClose).checked);
    }

    #[test]
    fn rows_show_their_keys_after_a_tab() {
        let rows = entries(&PinTransformState::IDENTITY, false, false, true, &keys);
        let copy = rows[0].as_ref().expect("copy row");

        assert!(row_text(copy).ends_with(&format!("\t<{}>", ps::COPY)));
        let double_click = rows
            .iter()
            .flatten()
            .find(|e| e.action == MenuAction::ToggleDoubleClickClose)
            .expect("double-click row");
        assert!(!row_text(double_click).contains('\t'));
    }
}
