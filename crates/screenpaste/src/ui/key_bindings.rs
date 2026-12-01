//! Every in-app key of the capture and the pins (C# `KeyBindingsWindow.cs`), grouped as the
//! action table lists them, two keys per action. Click a field and press a key; ✕ unbinds
//! it, ↺ gives the action its default keys again. Keys two actions share where both can
//! run, or that a global hotkey takes, are named under the list and shown in the warning
//! colour. Saving writes only what differs from the defaults (`ShortcutMap::save_to`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use screenpaste_core::input::shortcut_key::ShortcutKey;
use screenpaste_core::settings::global_hotkey_table;
use screenpaste_core::settings::loc;
use screenpaste_core::settings::shortcut_actions::{self, ShortcutAction, ShortcutArea};
use screenpaste_core::settings::shortcut_conflicts::{self, ShortcutConflictKind};
use screenpaste_core::settings::shortcut_map::ShortcutMap;
use screenpaste_core::settings::shortcut_text;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, MINMAXINFO, PostMessageW, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_SIZE,
};
use windows::core::Result;

use super::controls;
use super::form::{At, Form, Kind, Part};
use super::keys::{self, Mode};
use super::shortcut_section::warning_text;
use super::{Frame, SIZE_MINIMIZED, WM_UI_KEYBOX, WM_UI_KEYS_SAVED, Which};
use crate::app::{self, AppCommand};
use crate::win::window::{ClassSpec, Handler};

/// Keys shown per action; more (a hand-edited file) are kept as they are.
const SLOTS: usize = 2;
const LABEL_WIDTH: f64 = 250.0;
const FIELD_WIDTH: f64 = 120.0;
const SMALL_BUTTON: f64 = 24.0;
const SIZE: (f64, f64) = (700.0, 720.0);
const MIN_SIZE: (f64, f64) = (560.0, 400.0);

const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.KeyBindings");

/// Open the key bindings over `owner` (the settings window), or bring the open one forward.
pub fn open(owner: HWND) {
    if super::activate_existing(Which::KeyBindings) {
        return;
    }
    if let Err(e) = try_open(owner) {
        app::log_error(&format!("opening the key bindings failed: {e}"));
    }
}

fn try_open(owner: HWND) -> Result<()> {
    let handler = Rc::new(RefCell::new(KeyBindings { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &loc::t("keys.title"),
            resizable: true,
            topmost: false,
            tool: false,
            owner: Some(owner),
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd, owner) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    // No field takes the keyboard at first: that would let the global hotkeys go at once.
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::KeyBindings, hwnd);
    super::show(hwnd, None);
    Ok(())
}

struct KeyBindings {
    ui: Option<Ui>,
}

struct ActionRow {
    action: &'static ShortcutAction,
    label: HWND,
    slots: [HWND; SLOTS],
    clears: [HWND; SLOTS],
    reset: HWND,
    /// Keys past the fields, kept as they are.
    extras: Vec<ShortcutKey>,
}

enum Line {
    Text(HWND),
    Row(usize),
}

struct Ui {
    form: Form,
    owner: HWND,
    hint: HWND,
    lines: Vec<Line>,
    rows: Vec<ActionRow>,
    warning: HWND,
    warning_shown: bool,
    reset_all: HWND,
    save: HWND,
    cancel: HWND,
}

impl Ui {
    fn build(hwnd: HWND, owner: HWND) -> Result<Ui> {
        let mut form = Form::new(hwnd, true)?;
        let hint = form.static_text(Part::Top, Kind::Hint, &loc::t("keys.hint"))?;
        let keys = ShortcutMap::from_settings(&app::settings());
        let mut lines = Vec::new();
        let mut rows = Vec::new();
        for (area, header) in [
            (ShortcutArea::Capture, "keys.area.capture"),
            (ShortcutArea::Pin, "keys.area.pin"),
        ] {
            lines.push(Line::Text(form.static_text(
                Part::Body,
                Kind::Header,
                &loc::t(header),
            )?));
            let mut group = None;
            for action in shortcut_actions::all().iter().filter(|a| a.area == area) {
                if group != Some(action.group) {
                    group = Some(action.group);
                    let text = loc::t(action.group);
                    lines.push(Line::Text(form.static_text(
                        Part::Body,
                        Kind::Group,
                        &text,
                    )?));
                }
                lines.push(Line::Row(rows.len()));
                rows.push(action_row(&mut form, action, keys.for_id(action.id))?);
            }
        }
        let warning = form.static_text(Part::Top, Kind::Warning, "")?;
        // Not the default or cancel button: Enter and Esc are keys to bind here.
        let reset_all = form.button(Part::Top, &loc::t("keys.resetAll"), None)?;
        let save = form.button(Part::Top, &loc::t("common.save"), None)?;
        let cancel = form.button(Part::Top, &loc::t("common.cancel"), None)?;
        let mut ui = Ui {
            form,
            owner,
            hint,
            lines,
            rows,
            warning,
            warning_shown: false,
            reset_all,
            save,
            cancel,
        };
        ui.update_warning();
        let (w, h) = (ui.form.px(SIZE.0), ui.form.px(SIZE.1));
        ui.form.place(w, h, At::Over(owner));
        ui.relayout();
        Ok(ui)
    }

    fn relayout(&mut self) {
        let f = &self.form;
        let top = [f.text_spaced(self.hint, 0.0, 8.0)];
        let mut body = Vec::new();
        for line in &self.lines {
            body.push(match *line {
                Line::Text(h) => f.text(h),
                Line::Row(i) => {
                    let r = &self.rows[i];
                    let mut cells = Vec::new();
                    for slot in 0..SLOTS {
                        let field = f.fixed(r.slots[slot], FIELD_WIDTH);
                        cells.push(if slot == 0 { field } else { f.gap(field, 6.0) });
                        cells.push(f.gap(f.fixed(r.clears[slot], SMALL_BUTTON), 2.0));
                    }
                    cells.push(f.gap(f.fixed(r.reset, SMALL_BUTTON), 6.0));
                    f.row_w(Some(r.label), LABEL_WIDTH, cells)
                }
            });
        }
        let mut footer = Vec::new();
        if self.warning_shown {
            footer.push(f.text_spaced(self.warning, 8.0, 0.0));
        }
        footer.push(f.buttons(&[self.reset_all], &[self.save, self.cancel], 12.0));
        self.form.arrange(&top, &body, &footer);
    }

    /// The keys as the fields hold them now.
    fn current_map(&self) -> ShortcutMap {
        self.rows
            .iter()
            .fold(ShortcutMap::defaults().clone(), |map, r| {
                let keys = r
                    .slots
                    .iter()
                    .filter_map(|&s| keys::shortcut(s))
                    .chain(r.extras.iter().copied());
                map.with(r.action.id, keys)
            })
    }

    /// Name the clashes and mark the fields whose key a warning names.
    fn update_warning(&mut self) {
        let map = self.current_map();
        let settings = app::settings();
        let global: Vec<(String, String)> = global_hotkey_table::all()
            .iter()
            .map(|h| (loc::t(h.label_key), (h.get)(&settings).to_owned()))
            .collect();
        let mut conflicts = shortcut_conflicts::in_app(&map, Some(&shortcut_text::name));
        conflicts.extend(
            shortcut_conflicts::global(global, &map, &shortcut_text::name)
                .into_iter()
                .filter(|c| c.kind == ShortcutConflictKind::GlobalTakesInAppKey),
        );
        let clashing: HashSet<&str> = conflicts.iter().map(|c| c.key.as_str()).collect();
        let fields: Vec<HWND> = self.rows.iter().flat_map(|r| r.slots).collect();
        for field in fields {
            let flagged =
                keys::shortcut(field).is_some_and(|k| clashing.contains(k.to_string().as_str()));
            self.form.set_flagged(field, flagged);
        }
        controls::set_text(self.warning, &warning_text(&conflicts));
        self.warning_shown = !conflicts.is_empty();
    }

    fn set_row(&mut self, row: usize, keys_to_show: &[ShortcutKey]) {
        let r = &mut self.rows[row];
        r.extras = keys_to_show.iter().skip(SLOTS).copied().collect();
        for (i, &slot) in r.slots.iter().enumerate() {
            keys::set_shortcut(slot, keys_to_show.get(i).copied());
        }
    }

    fn reset_all(&mut self) {
        for i in 0..self.rows.len() {
            let defaults = self.rows[i].action.default_keys().to_vec();
            self.set_row(i, &defaults);
        }
    }

    /// A button was pressed; true when the keys changed.
    fn on_click(&mut self, hwnd: HWND, from: HWND) -> bool {
        if from == self.reset_all {
            self.reset_all();
            return true;
        }
        if from == self.save {
            app::update_settings(|s| self.current_map().save_to(s));
            // SAFETY: telling the settings window (our owner) to check its warnings again.
            unsafe {
                let _ = PostMessageW(Some(self.owner), WM_UI_KEYS_SAVED, WPARAM(0), LPARAM(0));
            }
            close(hwnd);
            return false;
        }
        if from == self.cancel {
            close(hwnd);
            return false;
        }
        for i in 0..self.rows.len() {
            let r = &self.rows[i];
            if from == r.reset {
                let (defaults, first) = (r.action.default_keys().to_vec(), r.slots[0]);
                self.set_row(i, &defaults);
                focus(first);
                return true;
            }
            if let Some(slot) = r.clears.iter().position(|&c| c == from) {
                let field = r.slots[slot];
                keys::set_shortcut(field, None);
                focus(field);
                return true;
            }
        }
        false
    }
}

fn action_row(
    form: &mut Form,
    action: &'static ShortcutAction,
    keys_now: &[ShortcutKey],
) -> Result<ActionRow> {
    let label = form.label(Part::Body, &shortcut_text::name(action))?;
    let mut slots = [HWND::default(); SLOTS];
    let mut clears = [HWND::default(); SLOTS];
    for i in 0..SLOTS {
        slots[i] = form.key_box(Part::Body)?;
        keys::attach(slots[i], Mode::Shortcut);
        keys::set_shortcut(slots[i], keys_now.get(i).copied());
        clears[i] = form.create(
            Part::Body,
            Kind::Button,
            windows::core::w!("BUTTON"),
            "✕",
            (0, Default::default()),
            None,
        )?;
        form.tooltip(clears[i], &loc::t("keys.clear"))?;
    }
    let reset = form.create(
        Part::Body,
        Kind::Button,
        windows::core::w!("BUTTON"),
        "↺",
        (0, Default::default()),
        None,
    )?;
    form.tooltip(reset, &loc::t("keys.reset"))?;
    Ok(ActionRow {
        action,
        label,
        slots,
        clears,
        reset,
        extras: keys_now.iter().skip(SLOTS).copied().collect(),
    })
}

fn focus(hwnd: HWND) {
    // SAFETY: focusing our own control.
    unsafe {
        let _ = SetFocus(Some(hwnd));
    }
}

impl Handler for KeyBindings {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (_, code) = super::command_of(wparam);
                // IDOK / IDCANCEL from Enter and Esc are ignored: those are keys to bind.
                if code == BN_CLICKED && lparam.0 != 0 && ui.on_click(hwnd, HWND(lparam.0 as _)) {
                    ui.update_warning();
                    ui.relayout();
                }
            }
            m if m == WM_UI_KEYBOX => {
                ui.update_warning();
                ui.relayout();
            }
            // Minimized, the client area is empty: nothing to lay out.
            WM_SIZE if wparam.0 != SIZE_MINIMIZED => ui.relayout(),
            WM_GETMINMAXINFO => {
                // SAFETY: WM_GETMINMAXINFO's lParam points to a MINMAXINFO to fill in.
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let (w, h) = ui
                    .form
                    .window_size(ui.form.px(MIN_SIZE.0), ui.form.px(MIN_SIZE.1));
                info.ptMinTrackSize.x = w;
                info.ptMinTrackSize.y = h;
            }
            WM_DPICHANGED => {
                ui.form.dpi_changed(wparam, lparam);
                ui.relayout();
            }
            WM_CLOSE => close(hwnd),
            WM_DESTROY => {
                cleanup(hwnd);
                return None;
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn cleanup(hwnd: HWND) {
    super::unregister(Which::KeyBindings, hwnd);
    app::post(AppCommand::HoldHotkeys(false));
}

fn close(hwnd: HWND) {
    cleanup(hwnd);
    super::destroy(hwnd);
}
