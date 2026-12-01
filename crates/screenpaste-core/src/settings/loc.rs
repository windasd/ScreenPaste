//! Lightweight string localization (C# `Loc.cs`). Call [`init`] once at startup (and
//! again when the language changes), then [`t`] / [`tf`] look up UI strings. Simplified
//! Chinese is intentionally excluded.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::loc_table::TABLE;

/// A selectable UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LangOption {
    pub code: &'static str,
    pub native: &'static str,
    pub flag_code: &'static str,
}

pub const LANGUAGES: [LangOption; 7] = [
    LangOption {
        code: "zh-Hant",
        native: "繁體中文",
        flag_code: "tw",
    },
    LangOption {
        code: "en",
        native: "English",
        flag_code: "us",
    },
    LangOption {
        code: "ja",
        native: "日本語",
        flag_code: "jp",
    },
    LangOption {
        code: "ko",
        native: "한국어",
        flag_code: "kr",
    },
    LangOption {
        code: "fr",
        native: "Français",
        flag_code: "fr",
    },
    LangOption {
        code: "de",
        native: "Deutsch",
        flag_code: "de",
    },
    LangOption {
        code: "es",
        native: "Español",
        flag_code: "es",
    },
];

const FALLBACK: &str = "en";

/// Column of each language in [`TABLE`]: en, zh-Hant, ja, ko, fr, de, es.
const COLUMNS: [&str; 7] = ["en", "zh-Hant", "ja", "ko", "fr", "de", "es"];

/// Index into [`COLUMNS`] of the current language; zh-Hant until [`init`] runs.
static CURRENT: AtomicUsize = AtomicUsize::new(1);

fn lookup() -> &'static HashMap<&'static str, &'static [&'static str; 7]> {
    static MAP: OnceLock<HashMap<&'static str, &'static [&'static str; 7]>> = OnceLock::new();
    MAP.get_or_init(|| TABLE.iter().map(|(k, v)| (*k, v)).collect())
}

fn column_of(code: &str) -> usize {
    COLUMNS.iter().position(|c| *c == code).unwrap_or(0)
}

/// Make the effective language `setting` ("System" or empty follows
/// `system_ui_culture`, a culture name such as "zh-TW" or "ja-JP").
pub fn init(setting: Option<&str>, system_ui_culture: &str) {
    CURRENT.store(
        column_of(resolve(setting, system_ui_culture)),
        Ordering::Relaxed,
    );
}

/// The current language code ("zh-Hant", "en" ...).
pub fn current() -> &'static str {
    COLUMNS[CURRENT.load(Ordering::Relaxed)]
}

/// Resolve the effective language; "System" follows the OS UI culture, of which only
/// Traditional Chinese regions map to zh-Hant (Simplified falls back to English).
pub fn resolve(setting: Option<&str>, system_ui_culture: &str) -> &'static str {
    if let Some(s) = setting.map(str::trim).filter(|s| !s.is_empty()) {
        if !s.eq_ignore_ascii_case("System") {
            return normalize(s);
        }
    }

    let culture = system_ui_culture.trim();
    if culture.len() >= 2 && culture[..2].eq_ignore_ascii_case("zh") {
        let n = culture.to_ascii_lowercase();
        if ["hant", "tw", "hk", "mo"].iter().any(|r| n.contains(r)) {
            return "zh-Hant";
        }
        return FALLBACK;
    }
    normalize(culture.get(..2).unwrap_or(culture))
}

fn normalize(code: &str) -> &'static str {
    let code = code.trim();
    if let Some(l) = LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(code)) {
        return l.code;
    }
    // match by two-letter prefix (e.g. "ja-JP" -> "ja")
    let two = code.get(..2).unwrap_or(code).to_ascii_lowercase();
    if two.is_empty() {
        return FALLBACK;
    }
    LANGUAGES
        .iter()
        .find(|l| l.code.to_ascii_lowercase().starts_with(&two))
        .map_or(FALLBACK, |l| l.code)
}

/// The string for `key` in the current language, falling back to English, then to the key.
pub fn t(key: &str) -> String {
    t_in(current(), key)
}

/// [`t`] in an explicit language.
pub fn t_in(lang: &str, key: &str) -> String {
    match lookup().get(key) {
        Some(row) => {
            let s = row[column_of(lang)];
            if s.is_empty() {
                row[0].to_owned()
            } else {
                s.to_owned()
            }
        }
        None => key.to_owned(),
    }
}

/// [`t`] with `string.Format`-style `{0}`, `{1}` ... placeholders filled from `args`.
pub fn tf(key: &str, args: &[&dyn Display]) -> String {
    format_placeholders(&t(key), args)
}

/// Replace `{n}` with `args[n]`; `{{` and `}}` are literal braces. A placeholder with no
/// argument is left as written.
pub fn format_placeholders(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if chars.peek().map(|&(_, n)| n) == Some('{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek().map(|&(_, n)| n) == Some('}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let rest = &template[i + 1..];
                match rest.find('}') {
                    Some(end) if rest[..end].chars().all(|d| d.is_ascii_digit()) && end > 0 => {
                        let index: usize = rest[..end].parse().unwrap_or(usize::MAX);
                        match args.get(index) {
                            Some(arg) => out.push_str(&arg.to_string()),
                            None => out.push_str(&template[i..i + end + 2]),
                        }
                        for _ in 0..=end {
                            chars.next();
                        }
                    }
                    _ => out.push('{'),
                }
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_the_setting_then_the_system() {
        assert_eq!(resolve(Some("ja"), "en-US"), "ja");
        assert_eq!(resolve(Some("ja-JP"), "en-US"), "ja");
        assert_eq!(resolve(Some("System"), "zh-TW"), "zh-Hant");
        assert_eq!(resolve(None, "zh-Hant-HK"), "zh-Hant");
        assert_eq!(resolve(None, "zh-CN"), "en");
        assert_eq!(resolve(Some(""), "de-DE"), "de");
        assert_eq!(resolve(None, "ru-RU"), "en");
        assert_eq!(resolve(Some("zh-Hant"), "en-US"), "zh-Hant");
    }

    #[test]
    fn lookup_falls_back_to_the_key() {
        assert_eq!(t_in("en", "tray.exit"), "Exit");
        assert_eq!(t_in("zh-Hant", "tray.exit"), "結束");
        assert_eq!(t_in("en", "no.such.key"), "no.such.key");
    }

    #[test]
    fn placeholders_fill_from_args() {
        assert_eq!(format_placeholders("a {0} b {1}", &[&1, &"x"]), "a 1 b x");
        assert_eq!(format_placeholders("{{0}} {0}", &[&7]), "{0} 7");
        assert_eq!(format_placeholders("{2} {x}", &[&1]), "{2} {x}");
    }

    #[test]
    fn every_row_has_english() {
        assert!(TABLE.iter().all(|(_, row)| !row[0].is_empty()));
    }
}
