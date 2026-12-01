//! The settings window (C# `SettingsWindow.cs`): language, theme, startup, the capture and
//! pin behaviour, updates, the hotkeys (`shortcut_section.rs`), the output actions,
//! recording, and the save folder. The tools' defaults and the in-app keys have windows of
//! their own, opened from here. Saving writes the settings and tells the app
//! (`ApplySettingsChanged`).

use std::cell::RefCell;
use std::rc::Rc;

use screenpaste_core::editor::output_action::OutputAction;
use screenpaste_core::output::pin_double_click_action::PinDoubleClickAction;
use screenpaste_core::settings::app_settings::AppSettings;
use screenpaste_core::settings::loc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
};
use windows::core::Result;

use super::controls::{self, Choice, IDCANCEL, IDOK};
use super::form::{At, Form, Kind, Part};
use super::layout::Item;
use super::shortcut_section::ShortcutSection;
use super::{Frame, WM_UI_FOLDER, WM_UI_KEYBOX, WM_UI_KEYS_SAVED, Which};
use crate::app::{self, AppCommand};
use crate::win::window::{ClassSpec, Handler};

const WIDTH: f64 = 520.0;
const MAX_HEIGHT: f64 = 720.0;
const CLASS: ClassSpec = ClassSpec::new("ScreenPaste.Settings");

/// Open the settings window, or bring the open one to the front.
pub fn open() {
    if super::activate_existing(Which::Settings) {
        return;
    }
    if let Err(e) = try_open() {
        app::log_error(&format!("opening the settings window failed: {e}"));
    }
}

fn try_open() -> Result<()> {
    let handler = Rc::new(RefCell::new(SettingsWindow { ui: None }));
    let hwnd = super::create_frame(
        &Frame {
            class: &CLASS,
            title: &loc::t("set.title"),
            resizable: false,
            topmost: false,
            tool: false,
            owner: None,
        },
        handler.clone(),
    )?;
    let ui = match Ui::build(hwnd) {
        Ok(ui) => ui,
        Err(e) => {
            super::destroy(hwnd);
            return Err(e);
        }
    };
    let focus = ui.language.hwnd;
    handler.borrow_mut().ui = Some(ui);
    super::register(Which::Settings, hwnd);
    super::show(hwnd, Some(focus));
    Ok(())
}

struct SettingsWindow {
    ui: Option<Ui>,
}

/// One line of the window, top to bottom.
enum Line {
    /// A header or a hint.
    Text(HWND),
    /// A label (or none) and a control filling the rest.
    Field(Option<HWND>, HWND),
    /// A button at its own width, under the label column.
    Button(HWND),
    Shortcuts,
    Folder {
        label: HWND,
        edit: HWND,
        browse: HWND,
    },
}

struct Ui {
    form: Form,
    lines: Vec<Line>,
    language: Choice<String>,
    theme: Choice<String>,
    startup: HWND,
    confirm_discard: HWND,
    tool_defaults: HWND,
    pin_zoom: HWND,
    pin_double_click: Choice<PinDoubleClickAction>,
    check_startup: HWND,
    check_now: HWND,
    shortcuts: ShortcutSection,
    enter: Choice<OutputAction>,
    double_click: Choice<OutputAction>,
    middle_click: Choice<OutputAction>,
    record_format: Choice<String>,
    record_fps: Choice<i32>,
    record_audio: Choice<String>,
    record_cursor: HWND,
    skip_editor: HWND,
    save_dir: HWND,
    browse: HWND,
    save: HWND,
    cancel: HWND,
}

/// Adds lines to the window as they are created.
struct Builder<'a> {
    form: &'a mut Form,
    lines: Vec<Line>,
}

impl Builder<'_> {
    fn text(&mut self, kind: Kind, key: &str) -> Result<()> {
        let h = self.form.static_text(Part::Body, kind, &loc::t(key))?;
        self.lines.push(Line::Text(h));
        Ok(())
    }

    fn check(&mut self, key: &str, checked: bool) -> Result<HWND> {
        let h = self.form.check(Part::Body, &loc::t(key), checked)?;
        self.lines.push(Line::Field(None, h));
        Ok(h)
    }

    fn button(&mut self, key: &str) -> Result<HWND> {
        let h = self.form.button(Part::Body, &loc::t(key), None)?;
        self.lines.push(Line::Button(h));
        Ok(h)
    }

    fn choice<T: PartialEq>(
        &mut self,
        key: &str,
        items: Vec<(T, String)>,
        is_selected: impl Fn(&T) -> bool,
    ) -> Result<Choice<T>> {
        let label = self.form.label(Part::Body, &loc::t(key))?;
        let choice = Choice::new(self.form, Part::Body, items, is_selected)?;
        self.lines.push(Line::Field(Some(label), choice.hwnd));
        Ok(choice)
    }

    /// A combo of string values (matched ignoring case, C# `ValueCombo`).
    fn values(
        &mut self,
        key: &str,
        items: &[(&str, String)],
        selected: &str,
    ) -> Result<Choice<String>> {
        let items = items
            .iter()
            .map(|(v, t)| ((*v).to_owned(), t.clone()))
            .collect();
        self.choice(key, items, |v: &String| {
            v.eq_ignore_ascii_case(selected.trim())
        })
    }

    fn output_action(
        &mut self,
        key: &str,
        setting: &str,
        fallback: OutputAction,
    ) -> Result<Choice<OutputAction>> {
        let current = OutputAction::parse(setting, fallback);
        let items = OutputAction::ALL
            .iter()
            .map(|&a| (a, output_label(a)))
            .collect();
        self.choice(key, items, |a| *a == current)
    }
}

impl Ui {
    fn build(hwnd: HWND) -> Result<Ui> {
        let s = app::settings();
        let mut form = Form::new(hwnd, true)?;
        let mut b = Builder {
            form: &mut form,
            lines: Vec::new(),
        };

        b.text(Kind::Header, "set.appearance")?;
        let mut languages = vec![("System".to_owned(), loc::t("theme.system"))];
        languages.extend(
            loc::LANGUAGES
                .iter()
                .map(|l| (l.code.to_owned(), l.native.to_owned())),
        );
        let language = b.choice("set.language", languages, |v| {
            v.eq_ignore_ascii_case(s.language.trim())
        })?;
        let theme = b.values(
            "set.theme",
            &[
                ("System", loc::t("theme.system")),
                ("Light", loc::t("theme.light")),
                ("Dark", loc::t("theme.dark")),
            ],
            &s.theme,
        )?;
        let startup = b.check("set.startup", s.run_at_startup)?;
        let confirm_discard = b.check("set.confirmDiscard", s.confirm_discard_edits)?;

        b.text(Kind::Header, "set.annotation")?;
        b.text(Kind::Hint, "set.annotationHint")?;
        let tool_defaults = b.button("set.toolDefaults")?;

        b.text(Kind::Header, "set.pins")?;
        let pin_zoom = b.check("set.pinZoomAtCursor", s.pin_zoom_at_cursor)?;
        let current = PinDoubleClickAction::parse(s.pin_double_click_action.as_str());
        let items = PinDoubleClickAction::ALL
            .iter()
            .map(|&a| (a, pin_double_click_label(a)))
            .collect();
        let pin_double_click = b.choice("set.pinDblClick", items, |a| *a == current)?;
        b.text(Kind::Hint, "set.pinDblClickHint")?;

        b.text(Kind::Header, "set.updates")?;
        let check_startup = b.check("set.checkStartup", s.check_update_on_startup)?;
        let check_now = b.button("set.checkNow")?;

        let shortcuts = ShortcutSection::build(b.form, &s)?;
        b.lines.push(Line::Shortcuts);

        b.text(Kind::Header, "set.outputActions")?;
        b.text(Kind::Hint, "set.outputActionsHint")?;
        let enter = b.output_action("set.enterAction", &s.enter_action, OutputAction::Copy)?;
        let double_click = b.output_action(
            "set.dblClickAction",
            &s.double_click_action,
            OutputAction::Copy,
        )?;
        let middle_click = b.output_action(
            "set.middleClickAction",
            &s.middle_click_action,
            OutputAction::Pin,
        )?;

        b.text(Kind::Header, "set.recording")?;
        let formats = [
            ("gif", "GIF".to_owned()),
            ("mp4", "MP4".to_owned()),
            ("webp", "WebP".to_owned()),
        ];
        let record_format = b.values("set.recordFormat", &formats, &s.record_format)?;
        let fps = [10, 15, 20, 24, 30]
            .iter()
            .map(|&f| (f, f.to_string()))
            .collect();
        let record_fps = b.choice("set.recordFps", fps, |&f| f == s.record_fps)?;
        let audio = [
            ("none", loc::t("audio.none")),
            ("system", loc::t("audio.system")),
            ("mic", loc::t("audio.mic")),
            ("both", loc::t("audio.both")),
        ];
        let record_audio = b.values(
            "set.recordAudio",
            &audio,
            audio_token(&s.record_audio_source),
        )?;
        b.text(Kind::Hint, "set.recordAudioHint")?;
        let record_cursor = b.check("set.recordCursor", s.record_capture_cursor)?;
        let skip_editor = b.check("set.skipEditor", s.record_skip_editor)?;

        b.text(Kind::Header, "set.saveSection")?;
        let label = b.form.label(Part::Body, &loc::t("set.saveFolder"))?;
        let save_dir = b.form.edit(Part::Body, &s.save_directory)?;
        let browse = b.form.button(Part::Body, &loc::t("set.browse"), None)?;
        b.lines.push(Line::Folder {
            label,
            edit: save_dir,
            browse,
        });
        let lines = b.lines;

        let save = form.button(Part::Top, &loc::t("common.save"), Some(IDOK))?;
        let cancel = form.button(Part::Top, &loc::t("common.cancel"), None)?;
        let mut ui = Ui {
            form,
            lines,
            language,
            theme,
            startup,
            confirm_discard,
            tool_defaults,
            pin_zoom,
            pin_double_click,
            check_startup,
            check_now,
            shortcuts,
            enter,
            double_click,
            middle_click,
            record_format,
            record_fps,
            record_audio,
            record_cursor,
            skip_editor,
            save_dir,
            browse,
            save,
            cancel,
        };
        ui.fit(true);
        Ok(ui)
    }

    fn body(&self) -> Vec<Item<HWND>> {
        let f = &self.form;
        let mut items = Vec::new();
        for line in &self.lines {
            match *line {
                Line::Text(h) => items.push(f.text(h)),
                Line::Field(label, h) => items.push(f.row(label, vec![f.fill(h)])),
                Line::Button(h) => items.push(f.row(None, vec![f.natural(h)])),
                Line::Shortcuts => items.extend(self.shortcuts.items(f)),
                Line::Folder {
                    label,
                    edit,
                    browse,
                } => items.push(f.row(Some(label), vec![f.fill(edit), f.natural(browse)])),
            }
        }
        items
    }

    fn footer(&self) -> Vec<Item<HWND>> {
        vec![self.form.buttons(&[], &[self.save, self.cancel], 8.0)]
    }

    /// Size the window to its content (at most 720 DIPs tall) the first time; lay it out.
    fn fit(&mut self, first: bool) {
        let (body, footer) = (self.body(), self.footer());
        if first {
            let width = self.form.px(WIDTH);
            let height = self
                .form
                .natural_height(&[], &body, &footer, width)
                .min(self.form.px(MAX_HEIGHT));
            self.form.place(width, height, At::Screen);
        }
        self.form.arrange(&[], &body, &footer);
    }

    fn relayout(&mut self) {
        self.fit(false);
    }

    fn save(&self, s: &mut AppSettings) {
        let value = |c: &Choice<String>| c.value().cloned().unwrap_or_default();
        s.language = value(&self.language);
        s.theme = value(&self.theme);
        s.run_at_startup = controls::is_checked(self.startup);
        s.confirm_discard_edits = controls::is_checked(self.confirm_discard);
        s.check_update_on_startup = controls::is_checked(self.check_startup);
        s.save_directory = controls::text(self.save_dir).trim().to_owned();

        self.shortcuts.save(s);
        let action =
            |c: &Choice<OutputAction>| c.value().copied().unwrap_or_default().token().to_owned();
        s.enter_action = action(&self.enter);
        s.double_click_action = action(&self.double_click);
        s.middle_click_action = action(&self.middle_click);

        // A double-click chosen here was chosen knowingly, so the pin's one-time tip is not
        // needed after; saving the same choice again leaves the tip as it was.
        s.pin_zoom_at_cursor = controls::is_checked(self.pin_zoom);
        if let Some(&double_click) = self.pin_double_click.value() {
            if double_click != PinDoubleClickAction::parse(s.pin_double_click_action.as_str()) {
                s.pin_double_click_tip_shown = true;
            }
            s.pin_double_click_action = double_click.to_token().to_owned();
        }

        s.record_format = value(&self.record_format);
        s.record_audio_source = value(&self.record_audio);
        s.record_capture_cursor = controls::is_checked(self.record_cursor);
        s.record_skip_editor = controls::is_checked(self.skip_editor);
        if let Some(&fps) = self.record_fps.value() {
            s.record_fps = fps;
        }
    }

    fn on_click(&mut self, hwnd: HWND, from: HWND) {
        if from == self.tool_defaults {
            super::tool_defaults::open(hwnd);
        } else if from == self.check_now {
            super::update::check(false);
        } else if from == self.browse {
            super::folder_dialog::pick(hwnd, &controls::text(self.save_dir));
        } else if from == self.cancel {
            close(hwnd);
        } else if self.shortcuts.on_click(from, hwnd) {
            self.relayout();
        }
    }
}

/// "System", "Mic" ... as the recording setting stores it (C# `AudioSources.Parse`).
fn audio_token(setting: &str) -> &'static str {
    match setting.trim().to_ascii_lowercase().as_str() {
        "system" => "system",
        "mic" | "microphone" => "mic",
        "both" => "both",
        _ => "none",
    }
}

fn output_label(action: OutputAction) -> String {
    loc::t(match action {
        OutputAction::Copy => "out.copy",
        OutputAction::Pin => "action.pin",
        OutputAction::Save => "out.save",
        OutputAction::QuickSave => "set.quickSave",
        OutputAction::CopyAndPin => "out.copyAndPin",
        OutputAction::None => "out.none",
    })
}

fn pin_double_click_label(action: PinDoubleClickAction) -> String {
    loc::t(match action {
        PinDoubleClickAction::Close => "pin.close",
        PinDoubleClickAction::Thumbnail => "pin.thumbnail",
        PinDoubleClickAction::None => "out.none",
    })
}

impl Handler for SettingsWindow {
    fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let ui = self.ui.as_mut()?;
        if let Some(r) = ui.form.handle(msg, wparam, lparam) {
            return Some(r);
        }
        match msg {
            WM_COMMAND => {
                let (id, code) = super::command_of(wparam);
                if id == IDOK {
                    // Only what the window changed lands on the settings as they are now.
                    let before = app::settings();
                    let mut edited = before.clone();
                    ui.save(&mut edited);
                    app::update_settings(|s| s.merge_changes(&before, &edited));
                    close(hwnd);
                    app::post(AppCommand::ApplySettingsChanged);
                } else if id != IDCANCEL && code == BN_CLICKED && lparam.0 != 0 {
                    ui.on_click(hwnd, HWND(lparam.0 as _));
                }
            }
            m if m == WM_UI_KEYBOX => {
                if ui.shortcuts.is_field(HWND(wparam.0 as _)) && ui.shortcuts.update_warning() {
                    ui.relayout();
                }
            }
            m if m == WM_UI_KEYS_SAVED => {
                if ui.shortcuts.update_warning() {
                    ui.relayout();
                }
            }
            m if m == WM_UI_FOLDER => {
                // SAFETY: WM_UI_FOLDER is only posted by folder_dialog::pick with this type.
                let picked = unsafe { super::take_posted::<Option<String>>(lparam) };
                if let Some(path) = *picked {
                    controls::set_text(ui.save_dir, &path);
                }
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
    super::unregister(Which::Settings, hwnd);
    // A hotkey field may have had the keyboard.
    app::post(AppCommand::HoldHotkeys(false));
}

fn close(hwnd: HWND) {
    cleanup(hwnd);
    super::destroy(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_settings_read_like_csharp() {
        assert_eq!(audio_token("System"), "system");
        assert_eq!(audio_token(" microphone "), "mic");
        assert_eq!(audio_token("BOTH"), "both");
        assert_eq!(audio_token("whatever"), "none");
    }
}
