//! The settings window's shortcut rows (C# `ShortcutSettingsSection.cs`): the global hotkeys
//! (`global_hotkey_table`), the extra snip modes under "More hotkeys" with the delayed snip's
//! delay, and the button to every in-app key of the capture and the pins (the key bindings
//! window). A global hotkey used twice, or on an in-app key, is named under the rows as it
//! is typed (`shortcut_conflicts`).

use screenpaste_core::capture::custom_snip_request::CustomSnipRequest;
use screenpaste_core::input::shortcut_key::ShortcutKey;
use screenpaste_core::settings::app_settings::AppSettings;
use screenpaste_core::settings::global_hotkey_table::{self, GlobalHotkey};
use screenpaste_core::settings::loc;
use screenpaste_core::settings::shortcut_conflicts::{
    self, ShortcutConflict, ShortcutConflictKind,
};
use screenpaste_core::settings::shortcut_map::ShortcutMap;
use screenpaste_core::settings::shortcut_text;
use windows::Win32::Foundation::HWND;
use windows::core::Result;

use super::controls;
use super::custom_snip::format_number;
use super::form::{Form, Kind, Part};
use super::keys::{self, Mode};
use super::layout::Item;
use crate::app;

struct Row {
    hotkey: &'static GlobalHotkey,
    label: HWND,
    field: HWND,
}

pub struct ShortcutSection {
    header: HWND,
    hint: HWND,
    rows: Vec<Row>,
    more: HWND,
    more_open: bool,
    delay_label: HWND,
    delay: HWND,
    in_app_header: HWND,
    in_app_hint: HWND,
    edit_keys: HWND,
    warning: HWND,
    warning_shown: bool,
}

impl ShortcutSection {
    pub fn build(form: &mut Form, settings: &AppSettings) -> Result<ShortcutSection> {
        let header = form.static_text(Part::Body, Kind::Header, &loc::t("set.hotkeys"))?;
        let hint = form.static_text(Part::Body, Kind::Hint, &loc::t("set.hotkeyHint"))?;
        let mut rows = Vec::new();
        for hotkey in global_hotkey_table::all() {
            let label = form.label(Part::Body, &loc::t(hotkey.label_key))?;
            let field = form.key_box(Part::Body)?;
            keys::attach(field, Mode::Gesture);
            keys::set_gesture(field, (hotkey.get)(settings));
            rows.push(Row {
                hotkey,
                label,
                field,
            });
        }
        // The extra snip modes are folded away unless one is assigned.
        let more_open = global_hotkey_table::all()
            .iter()
            .any(|h| h.is_extra && !(h.get)(settings).trim().is_empty());
        let more = form.button(Part::Body, &more_label(more_open), None)?;
        let delay_label = form.label(Part::Body, &loc::t("set.snipDelay"))?;
        let delay = form.edit(
            Part::Body,
            &format_number(CustomSnipRequest::clamp_delay(settings.snip_delay_seconds)),
        )?;
        let in_app_header =
            form.static_text(Part::Body, Kind::Header, &loc::t("set.inAppShortcuts"))?;
        let in_app_hint = form.static_text(Part::Body, Kind::Hint, &loc::t("set.inAppHint"))?;
        let edit_keys = form.button(Part::Body, &loc::t("keys.edit"), None)?;
        let warning = form.static_text(Part::Body, Kind::Warning, "")?;
        let mut section = ShortcutSection {
            header,
            hint,
            rows,
            more,
            more_open,
            delay_label,
            delay,
            in_app_header,
            in_app_hint,
            edit_keys,
            warning,
            warning_shown: false,
        };
        section.update_warning();
        Ok(section)
    }

    /// The rows as they show now.
    pub fn items(&self, f: &Form) -> Vec<Item<HWND>> {
        let row = |r: &Row| f.row(Some(r.label), vec![f.fill(r.field)]);
        let mut items = vec![f.text(self.header), f.text(self.hint)];
        items.extend(self.rows.iter().filter(|r| !r.hotkey.is_extra).map(row));
        items.push(f.row(None, vec![f.natural(self.more)]));
        if self.more_open {
            items.extend(self.rows.iter().filter(|r| r.hotkey.is_extra).map(row));
            items.push(f.row(Some(self.delay_label), vec![f.fill(self.delay)]));
        }
        items.push(f.text(self.in_app_header));
        items.push(f.text(self.in_app_hint));
        items.push(f.row(None, vec![f.natural(self.edit_keys)]));
        if self.warning_shown {
            items.push(f.text(self.warning));
        }
        items
    }

    /// Write the hotkeys and the delay into `s`.
    pub fn save(&self, s: &mut AppSettings) {
        for row in &self.rows {
            (row.hotkey.set)(s, keys::gesture(row.field));
        }
        if let Some(seconds) = read_seconds(&controls::text(self.delay)) {
            s.snip_delay_seconds = CustomSnipRequest::clamp_delay(seconds);
        }
    }

    /// A button of this section was pressed; true when the layout changed.
    pub fn on_click(&mut self, from: HWND, window: HWND) -> bool {
        if from == self.more {
            self.more_open = !self.more_open;
            controls::set_text(self.more, &more_label(self.more_open));
            return true;
        }
        if from == self.edit_keys {
            super::key_bindings::open(window);
        }
        false
    }

    pub fn is_field(&self, hwnd: HWND) -> bool {
        self.rows.iter().any(|r| r.field == hwnd)
    }

    /// Name the clashes of the hotkeys as the fields hold them; true when the warning's
    /// size may have changed.
    pub fn update_warning(&mut self) -> bool {
        let fields: Vec<(String, String)> = self
            .rows
            .iter()
            .map(|r| (loc::t(r.hotkey.label_key), keys::gesture(r.field)))
            .collect();
        let map = ShortcutMap::from_settings(&app::settings());
        let conflicts = shortcut_conflicts::global(fields, &map, &shortcut_text::name);
        let text = warning_text(&conflicts);
        let changed = text != controls::text(self.warning);
        controls::set_text(self.warning, &text);
        self.warning_shown = !conflicts.is_empty();
        changed
    }
}

fn more_label(open: bool) -> String {
    format!(
        "{}  {}",
        loc::t("set.moreHotkeys"),
        if open { '▴' } else { '▾' }
    )
}

/// The seconds typed, in either decimal style; `None` keeps the setting.
fn read_seconds(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// One "⚠ ..." line per clash.
pub fn warning_text(conflicts: &[ShortcutConflict]) -> String {
    conflicts
        .iter()
        .map(|c| format!("⚠ {}", describe(c)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One warning line; the key bindings window words its own the same way.
pub fn describe(conflict: &ShortcutConflict) -> String {
    let names = conflict.names.join(", ");
    let key = match conflict.kind {
        ShortcutConflictKind::GlobalDuplicate => "conflict.global",
        ShortcutConflictKind::GlobalTakesInAppKey => "conflict.globalInApp",
        ShortcutConflictKind::InAppDuplicate => "conflict.inApp",
    };
    // Named as the fields show it ("Shift+1" for "!").
    let shown = ShortcutKey::parse(&conflict.key)
        .map(keys::shortcut_text_of)
        .unwrap_or_else(|| conflict.key.clone());
    loc::tf(key, &[&shown, &names])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_read_either_way_or_keep_the_setting() {
        assert_eq!(read_seconds("1.5"), Some(1.5));
        assert_eq!(read_seconds("1,5"), Some(1.5));
        assert_eq!(read_seconds(""), None);
        assert_eq!(read_seconds("x"), None);
    }

    #[test]
    fn more_label_points_the_way_it_folds() {
        assert!(more_label(true).ends_with('▴'));
        assert!(more_label(false).ends_with('▾'));
    }
}
