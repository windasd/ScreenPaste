//! User preferences, persisted as JSON under `%AppData%\ScreenPaste\settings.json`
//! (C# `AppSettings.cs`).
//!
//! Property names are the C# ones (PascalCase), so a settings file written by the C# app
//! loads unchanged and the C# app can read one written here. Unknown properties are
//! ignored and missing ones take their defaults, as with System.Text.Json.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    // ---- Hotkeys (human-friendly gesture strings, e.g. "F1", "Ctrl+Shift+A", "Ctrl+Z") ----
    /// 全域截圖熱鍵（系統層級）
    pub capture_hotkey: String,
    /// 系統匣選單可暫停截圖熱鍵（例如玩遊戲時讓出 F1），不清掉上面的設定
    pub capture_hotkey_enabled: bool,
    /// 全域區域錄影熱鍵（再按一次停止）
    pub record_hotkey: String,
    // 其他全域熱鍵（Snipaste 預設；留空即停用）
    pub snip_and_copy_hotkey: String,
    pub custom_snip_hotkey: String,
    pub paste_hotkey: String,
    pub hide_pins_hotkey: String,
    pub click_through_hotkey: String,
    // 更多截圖模式（預設皆未指定）
    pub snip_and_pin_hotkey: String,
    pub snip_copy_and_pin_hotkey: String,
    pub last_area_copy_hotkey: String,
    pub full_screen_copy_hotkey: String,
    pub active_window_hotkey: String,
    pub active_screen_hotkey: String,
    pub delayed_snip_hotkey: String,
    pub clear_snip_history_hotkey: String,
    /// 延遲截圖與自訂截圖的等待秒數（0–60）
    pub snip_delay_seconds: f64,
    // 編輯器內快捷鍵（皆可自訂）
    pub undo_hotkey: String,
    pub redo_hotkey: String,
    pub copy_hotkey: String,
    pub save_hotkey: String,
    pub quick_save_hotkey: String,
    pub pin_hotkey: String,
    pub print_hotkey: String,
    /// 清除所有標註（可復原；留空即停用）
    pub clear_all_hotkey: String,
    /// 截圖與貼圖內每個快速鍵的自訂按鍵（動作 id → 按鍵清單，空清單即停用）；只記錄改過的。
    pub key_bindings: BTreeMap<String, Vec<String>>,

    /// 框選完成後在範圍內按 Enter／雙擊／中鍵的動作：Copy | Pin | Save | QuickSave | CopyAndPin | None
    pub enter_action: String,
    pub double_click_action: String,
    pub middle_click_action: String,

    // ---- Marker pen defaults ----
    pub pen_width: f64,
    pub pen_color: String,
    pub pen_opacity: f64,

    // ---- Highlighter defaults ----
    pub highlighter_width: f64,
    pub highlighter_color: String,
    pub highlighter_opacity: f64,

    // ---- Blur defaults ----
    /// Gaussian | Mosaic
    pub blur_kind: String,
    pub gaussian_strength: f64,
    /// block size in px
    pub mosaic_strength: f64,

    // ---- Text defaults ----
    pub text_font: String,
    pub text_size: f64,
    pub text_color: String,
    pub text_bold: bool,
    pub text_italic: bool,
    pub text_strikethrough: bool,

    // ---- Shape defaults ----
    /// Rectangle | RoundedRectangle | Ellipse
    pub shape_kind: String,
    pub shape_filled: bool,
    pub shape_color: String,
    pub shape_width: f64,

    // ---- Number marker defaults ----
    /// 序號標記：圓的直徑（顏色沿用形狀顏色）
    pub number_size: f64,

    // ---- Eraser defaults ----
    pub eraser_width: f64,

    // ---- Magnifier ("local zoom") defaults ----
    pub magnify_shape: String,
    pub magnify_zoom: f64,
    pub magnify_border_width: f64,
    pub magnify_border_color: String,
    pub magnify_connector: bool,
    pub magnify_shadow: bool,
    pub magnify_smooth: bool,
    pub magnify_include_annotations: bool,

    // ---- Custom colour swatches added via the colour picker (hex, oldest first) ----
    pub custom_colors: Vec<String>,

    // ---- Line defaults (each end can be an arrowhead) ----
    pub line_width: f64,
    pub line_color: String,
    pub line_arrow_start: bool,
    pub line_arrow_end: bool,

    // ---- Appearance ----
    /// System | Light | Dark
    pub theme: String,
    /// System | zh-Hant | en | ja | ko | fr | de | es
    pub language: String,

    // ---- Behavior ----
    pub confirm_discard_edits: bool,
    pub snip_guide_lines: bool,
    pub snip_show_cursor: bool,
    /// 截圖歷史保留筆數 0–8（0 = 停用）
    pub snip_history_count: i32,
    /// 截圖歷史記憶體上限 MB（最多 512）
    pub snip_history_budget_mb: i32,
    pub pin_zoom_at_cursor: bool,
    pub max_recoverable_closed_pins: i32,
    /// Close | Thumbnail | None
    pub pin_double_click_action: String,
    pub pin_double_click_tip_shown: bool,
    pub pin_global_esc_closes_all: bool,
    /// Shift+雙擊貼圖切換的縮圖邊長（16–512）
    pub pin_thumbnail_size: i32,

    // ---- Startup ----
    pub run_at_startup: bool,

    // ---- Recording ----
    /// gif | mp4 | webp
    pub record_format: String,
    pub record_fps: i32,
    pub record_capture_cursor: bool,
    /// none | system | mic | both — audio only lands in MP4.
    pub record_audio_source: String,
    pub record_skip_editor: bool,

    // ---- Updates ----
    pub check_update_on_startup: bool,

    // ---- Output ----
    /// Empty until the app fills in `<My Pictures>\ScreenPaste` ([`AppSettings::ensure_save_directory`]).
    pub save_directory: String,

    /// Properties this version does not know (written by a newer app), kept so saving does
    /// not drop them.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for AppSettings {
    fn default() -> Self {
        let s = |v: &str| v.to_owned();
        Self {
            capture_hotkey: s("F1"),
            capture_hotkey_enabled: true,
            record_hotkey: s("F2"),
            snip_and_copy_hotkey: s("Ctrl+F1"),
            custom_snip_hotkey: s("Shift+F1"),
            paste_hotkey: s("F3"),
            hide_pins_hotkey: s("Shift+F3"),
            click_through_hotkey: String::new(),
            snip_and_pin_hotkey: String::new(),
            snip_copy_and_pin_hotkey: String::new(),
            last_area_copy_hotkey: String::new(),
            full_screen_copy_hotkey: String::new(),
            active_window_hotkey: String::new(),
            active_screen_hotkey: String::new(),
            delayed_snip_hotkey: String::new(),
            clear_snip_history_hotkey: String::new(),
            snip_delay_seconds: 3.0,
            undo_hotkey: s("Ctrl+Z"),
            redo_hotkey: s("Ctrl+Y"),
            copy_hotkey: s("Ctrl+C"),
            save_hotkey: s("Ctrl+S"),
            quick_save_hotkey: s("Ctrl+Shift+S"),
            pin_hotkey: s("Ctrl+T"),
            print_hotkey: s("Ctrl+P"),
            clear_all_hotkey: s("Ctrl+Shift+Z"),
            key_bindings: BTreeMap::new(),
            enter_action: s("Copy"),
            double_click_action: s("Copy"),
            middle_click_action: s("Pin"),
            pen_width: 4.0,
            pen_color: s("#FFFF3B30"),
            pen_opacity: 1.0,
            highlighter_width: 18.0,
            highlighter_color: s("#FFFFEB3B"),
            highlighter_opacity: 0.45,
            blur_kind: s("Gaussian"),
            gaussian_strength: 12.0,
            mosaic_strength: 12.0,
            text_font: s("Segoe UI"),
            text_size: 24.0,
            text_color: s("#FFFF3B30"),
            text_bold: false,
            text_italic: false,
            text_strikethrough: false,
            shape_kind: s("Rectangle"),
            shape_filled: false,
            shape_color: s("#FFFF3B30"),
            shape_width: 3.0,
            number_size: 28.0,
            eraser_width: 16.0,
            magnify_shape: s("RoundedRectangle"),
            magnify_zoom: 2.5,
            magnify_border_width: 3.0,
            magnify_border_color: s("#FFFF3B30"),
            magnify_connector: true,
            magnify_shadow: true,
            magnify_smooth: true,
            magnify_include_annotations: true,
            custom_colors: Vec::new(),
            line_width: 3.0,
            line_color: s("#FFFF3B30"),
            line_arrow_start: false,
            line_arrow_end: true,
            theme: s("System"),
            language: s("System"),
            confirm_discard_edits: true,
            snip_guide_lines: false,
            snip_show_cursor: false,
            snip_history_count: 8,
            snip_history_budget_mb: 512,
            pin_zoom_at_cursor: true,
            max_recoverable_closed_pins: 1,
            pin_double_click_action: s("Close"),
            pin_double_click_tip_shown: false,
            pin_global_esc_closes_all: true,
            pin_thumbnail_size: 64,
            run_at_startup: false,
            record_format: s("gif"),
            record_fps: 15,
            record_capture_cursor: true,
            record_audio_source: s("none"),
            record_skip_editor: false,
            check_update_on_startup: true,
            save_directory: String::new(),
            extra: serde_json::Map::new(),
        }
    }
}

impl AppSettings {
    /// Parse settings.json text; `None` when it is not a JSON object of settings.
    pub fn from_json(json: &str) -> Option<AppSettings> {
        serde_json::from_str(json).ok()
    }

    /// Indented JSON, as the C# app writes it.
    pub fn to_json(&self) -> String {
        // Serializing a struct of strings, numbers, maps and lists cannot fail.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Read `path`; the defaults when it is missing or corrupt (a broken file must never
    /// keep the app from starting).
    pub fn load(path: &Path) -> AppSettings {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|json| AppSettings::from_json(&json))
            .unwrap_or_default()
    }

    /// Write to `path`, creating its folder.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_json())
    }

    /// Apply what changed from `before` to `after` onto `self`, property by property, so a
    /// window that edited a snapshot does not undo changes made elsewhere meanwhile (a "don't
    /// ask again" ticked in a dialog while the settings window was open).
    pub fn merge_changes(&mut self, before: &AppSettings, after: &AppSettings) {
        use serde_json::Value;
        let (Ok(Value::Object(before)), Ok(Value::Object(after)), Ok(Value::Object(mut current))) = (
            serde_json::to_value(before),
            serde_json::to_value(after),
            serde_json::to_value(&*self),
        ) else {
            return;
        };
        for (key, value) in after {
            if before.get(&key) != Some(&value) {
                current.insert(key, value);
            }
        }
        if let Ok(merged) = serde_json::from_value(Value::Object(current)) {
            *self = merged;
        }
    }

    /// Fill in the default save folder when none is set (the C# default was computed from
    /// the user's Pictures folder, which only the platform layer knows).
    pub fn ensure_save_directory(&mut self, default_dir: &str) {
        if self.save_directory.trim().is_empty() {
            self.save_directory = default_dir.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_csharp_settings_file() {
        let json = r##"{
  "CaptureHotkey": "Ctrl+Shift+A",
  "PenWidth": 6,
  "PenColor": "#FF00FF00",
  "KeyBindings": { "capture.copy": [ "Ctrl+C", "Enter" ] },
  "SomethingNewer": 42
}"##;
        let s = AppSettings::from_json(json).unwrap();
        assert_eq!(s.capture_hotkey, "Ctrl+Shift+A");
        assert_eq!(s.pen_width, 6.0);
        assert_eq!(s.pen_color, "#FF00FF00");
        assert_eq!(s.key_bindings["capture.copy"], vec!["Ctrl+C", "Enter"]);
        // missing values keep their defaults
        assert_eq!(s.record_hotkey, "F2");
        assert!(s.line_arrow_end);
        // unknown properties survive a save
        assert_eq!(s.extra["SomethingNewer"], 42);
        assert!(s.to_json().contains("\"SomethingNewer\": 42"));
    }

    #[test]
    fn writes_pascal_case_and_round_trips() {
        let s = AppSettings {
            snip_history_count: 3,
            ..AppSettings::default()
        };
        let json = s.to_json();
        assert!(json.contains("\"SnipHistoryCount\": 3"));
        assert!(json.contains("\"MagnifyIncludeAnnotations\": true"));
        assert_eq!(AppSettings::from_json(&json), Some(s));
    }

    #[test]
    fn corrupt_text_is_not_settings() {
        assert_eq!(AppSettings::from_json("{ not json"), None);
        assert_eq!(AppSettings::from_json("[1, 2]"), None);
    }

    #[test]
    fn load_falls_back_to_defaults() {
        let s = AppSettings::load(Path::new("Z:/definitely/missing/settings.json"));
        assert_eq!(s, AppSettings::default());
    }

    #[test]
    fn merge_changes_keeps_what_others_changed_meanwhile() {
        let before = AppSettings::default();
        let after = AppSettings {
            pen_width: 9.0,
            ..before.clone()
        };
        let mut current = AppSettings {
            confirm_discard_edits: false,
            ..before.clone()
        };
        current.merge_changes(&before, &after);
        assert_eq!(current.pen_width, 9.0);
        assert!(
            !current.confirm_discard_edits,
            "an untouched property keeps its newer value"
        );
    }

    #[test]
    fn save_directory_is_filled_once() {
        let mut s = AppSettings::default();
        s.ensure_save_directory("C:/Pictures/ScreenPaste");
        assert_eq!(s.save_directory, "C:/Pictures/ScreenPaste");
        s.ensure_save_directory("D:/Other");
        assert_eq!(s.save_directory, "C:/Pictures/ScreenPaste");
    }
}
