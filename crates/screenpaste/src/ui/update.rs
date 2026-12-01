//! Checks GitHub Releases for a newer version and downloads its installer (C#
//! `UpdateChecker.cs`). The network work runs on worker threads; results come back to the
//! UI thread as posted messages: a check to a hidden message-only window that opens the
//! update window (or says the app is up to date), a download to the update window.

use std::fmt;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use screenpaste_core::settings::loc;
use serde_json::Value;

use super::{WM_UI_CHECKED, WM_UI_DOWNLOADED, WindowRef, http};
use crate::app;

const API_URL: &str = "https://api.github.com/repos/taida957789/ScreenPaste/releases/latest";
const ACCEPT: &str = "application/vnd.github+json";
/// A release's JSON is a few kilobytes; anything near this is not one.
const MAX_JSON_BYTES: u64 = 4 << 20;
/// The installer is a few megabytes.
const MAX_INSTALLER_BYTES: u64 = 512 << 20;

/// A three-part version, as the C# app compared them (`Version` cut to major.minor.build).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl Version {
    /// A release tag ("v1.10.0", "1.2") as .NET's `Version.TryParse` read it after the
    /// leading v: two to four numbers; a revision is dropped.
    pub fn parse(tag: &str) -> Option<Version> {
        let text = tag.trim().trim_start_matches(['v', 'V']);
        let parts: Vec<u32> = text
            .split('.')
            .map(|p| p.trim().parse::<u32>().ok())
            .collect::<Option<_>>()?;
        if !(2..=4).contains(&parts.len()) {
            return None;
        }
        Some(Version {
            major: parts[0],
            minor: parts[1],
            build: parts.get(2).copied().unwrap_or(0),
        })
    }

    /// This build's version.
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
            major: 1,
            minor: 0,
            build: 0,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

/// A newer release (C# `UpdateInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: Version,
    pub tag: String,
    /// The asset whose name ends in "setup.exe".
    pub setup_url: Option<String>,
    pub page_url: String,
    pub notes: String,
}

/// The release GitHub's "latest release" JSON describes, when it is newer than `current`;
/// `None` when it is not, or the JSON is not a release.
pub fn parse_release(json: &str, current: Version) -> Option<UpdateInfo> {
    let root: Value = serde_json::from_str(json).ok()?;
    let text = |v: &Value, name: &str| v.get(name).and_then(Value::as_str).unwrap_or("").to_owned();
    let tag = text(&root, "tag_name");
    let version = Version::parse(&tag)?;
    if version <= current {
        return None;
    }
    let setup_url = root
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| {
            assets
                .iter()
                .find(|a| text(a, "name").to_ascii_lowercase().ends_with("setup.exe"))
        })
        .map(|a| text(a, "browser_download_url"))
        .filter(|url| !url.is_empty());
    Some(UpdateInfo {
        version,
        tag,
        setup_url,
        page_url: text(&root, "html_url"),
        notes: text(&root, "body"),
    })
}

/// A finished check, posted from the worker.
pub(crate) struct CheckDone {
    silent_if_none: bool,
    /// `None`: up to date, or the check failed (the C# app did not tell them apart).
    found: Option<UpdateInfo>,
}

/// Check for a newer release in the background; a newer one opens the update window.
/// With `silent_if_none` (the check at startup) nothing is said when there is none.
pub fn check(silent_if_none: bool) {
    let sink = match super::sink() {
        Ok(h) => WindowRef::of(h),
        Err(e) => {
            app::log_error(&format!("update check: {e}"));
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name("update-check".to_owned())
        .spawn(move || {
            let found = match http::get_bytes(API_URL, Some(ACCEPT), MAX_JSON_BYTES) {
                Ok(body) => parse_release(&String::from_utf8_lossy(&body), Version::current()),
                Err(_) => None,
            };
            sink.post(
                WM_UI_CHECKED,
                CheckDone {
                    silent_if_none,
                    found,
                },
            );
        });
    if let Err(e) = spawned {
        app::log_error(&format!("update check: {e}"));
    }
}

/// Where the downloaded installer goes.
pub fn installer_path() -> PathBuf {
    std::env::temp_dir().join("ScreenPaste-update-setup.exe")
}

/// Download the installer at `url` in the background; `to` gets
/// [`WM_UI_DOWNLOADED`] with a `Result<PathBuf, String>`.
/// One download at a time: they all write the same file (a window closed mid-download
/// and opened again would otherwise start a second one into it).
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

pub(crate) fn download(url: String, to: WindowRef) {
    if DOWNLOADING.swap(true, Ordering::AcqRel) {
        to.post(
            WM_UI_DOWNLOADED,
            Err::<PathBuf, String>("a download is already running".to_owned()),
        );
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("update-download".to_owned())
        .spawn(move || {
            let result = download_to_file(&url);
            DOWNLOADING.store(false, Ordering::Release);
            to.post(WM_UI_DOWNLOADED, result);
        });
    if let Err(e) = spawned {
        DOWNLOADING.store(false, Ordering::Release);
        app::log_error(&format!("update download: {e}"));
        to.post(WM_UI_DOWNLOADED, Err::<PathBuf, String>(e.to_string()));
    }
}

fn download_to_file(url: &str) -> Result<PathBuf, String> {
    let path = installer_path();
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let result = http::get(url, None, MAX_INSTALLER_BYTES, &mut |chunk| {
        file.write_all(chunk).map_err(|e| e.to_string())
    })
    .and_then(|()| file.flush().map_err(|e| e.to_string()));
    drop(file);
    match result {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

/// A finished check, on the UI thread: a newer release opens the update window.
pub(crate) fn checked(done: CheckDone) {
    match done.found {
        Some(info) => super::update_window::open(info),
        None if !done.silent_if_none => {
            super::notice::show(&loc::tf("upd.upToDate", &[&Version::current()]))
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(major: u32, minor: u32, build: u32) -> Version {
        Version {
            major,
            minor,
            build,
        }
    }

    #[test]
    fn tags_parse_like_dotnet_versions() {
        assert_eq!(Version::parse("v1.10.0"), Some(v(1, 10, 0)));
        assert_eq!(Version::parse("V2.0"), Some(v(2, 0, 0)));
        assert_eq!(Version::parse("1.2.3.4"), Some(v(1, 2, 3)));
        assert_eq!(Version::parse("1"), None);
        assert_eq!(Version::parse("1.2.3-beta"), None);
        assert_eq!(Version::parse(""), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(v(1, 10, 0) > v(1, 9, 9));
        assert!(v(2, 0, 0) > v(1, 99, 99));
        assert_eq!(v(1, 10, 0).to_string(), "1.10.0");
    }

    const RELEASE: &str = r#"{
        "tag_name": "v1.11.0",
        "html_url": "https://github.com/taida957789/ScreenPaste/releases/tag/v1.11.0",
        "body": "Notes\r\n- one",
        "assets": [
            { "name": "ScreenPaste-1.11.0-portable.zip", "browser_download_url": "https://x/zip" },
            { "name": "ScreenPaste-1.11.0-Setup.EXE", "browser_download_url": "https://x/setup" }
        ]
    }"#;

    #[test]
    fn a_newer_release_is_an_update() {
        let info = parse_release(RELEASE, v(1, 10, 0)).expect("newer");
        assert_eq!(info.version, v(1, 11, 0));
        assert_eq!(info.tag, "v1.11.0");
        assert_eq!(info.setup_url.as_deref(), Some("https://x/setup"));
        assert!(info.page_url.ends_with("/v1.11.0"));
        assert_eq!(info.notes, "Notes\r\n- one");
    }

    #[test]
    fn the_same_or_an_older_release_is_none() {
        assert_eq!(parse_release(RELEASE, v(1, 11, 0)), None);
        assert_eq!(parse_release(RELEASE, v(2, 0, 0)), None);
    }

    #[test]
    fn a_release_without_an_installer_has_only_its_page() {
        let json = r#"{ "tag_name": "2.0.0", "html_url": "https://p", "assets": [] }"#;
        let info = parse_release(json, v(1, 0, 0)).expect("newer");
        assert_eq!(info.setup_url, None);
        assert_eq!(info.notes, "");
    }

    #[test]
    fn junk_is_no_release() {
        assert_eq!(parse_release("not json", v(1, 0, 0)), None);
        assert_eq!(
            parse_release(r#"{ "message": "rate limited" }"#, v(1, 0, 0)),
            None
        );
    }
}
