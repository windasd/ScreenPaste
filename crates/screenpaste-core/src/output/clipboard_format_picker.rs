//! Port of `src/ScreenPaste/Output/ClipboardFormatPicker.cs`.
//!
//! Which clipboard content the paste hotkey tries, best first, from the format names the
//! clipboard offers (and the copied files' names): the images, which keep their pixels as
//! they are, then image files, then text. `clipboard_pin_source` tries each until one loads.
//! Pure, so the order is unit tested. Format names are WPF's (`DataFormats`), and are matched
//! ignoring case.

/// A kind of clipboard content a pin can be made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardSourceKind {
    /// A PNG stream ("PNG", "image/png"): browsers, Office, other snipping tools; keeps alpha.
    Png,
    /// CF_DIBV5 ("Format17"): may carry alpha.
    DibV5,
    /// CF_DIB.
    Dib,
    /// CF_BITMAP, through the system's own conversion.
    Bitmap,
    /// A copied file that looks like an image.
    ImageFile,
    /// Plain text: a colour value, a path to an image, or text to show.
    Text,
    /// HTML with no plain text alongside, shown as its text.
    Html,
    /// Copied files that are not images: their names, as text.
    FileList,
}

/// One thing to try; `file_name` is set for [`ClipboardSourceKind::ImageFile`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClipboardSource {
    pub kind: ClipboardSourceKind,
    pub file_name: Option<String>,
}

impl ClipboardSource {
    pub const fn new(kind: ClipboardSourceKind) -> Self {
        Self {
            kind,
            file_name: None,
        }
    }

    pub fn image_file(file_name: impl Into<String>) -> Self {
        Self {
            kind: ClipboardSourceKind::ImageFile,
            file_name: Some(file_name.into()),
        }
    }
}

pub const PNG_FORMAT: &str = "PNG";
pub const PNG_MIME_FORMAT: &str = "image/png";
/// CF_DIBV5 has no registered name; WPF calls it this.
pub const DIB_V5_FORMAT: &str = "Format17";
pub const DIB_FORMAT: &str = "DeviceIndependentBitmap";
pub const BITMAP_FORMAT: &str = "Bitmap";
pub const FILE_DROP_FORMAT: &str = "FileDrop";
pub const HTML_FORMAT: &str = "HTML Format";
const TEXT_FORMATS: [&str; 4] = ["UnicodeText", "Text", "OEMText", "System.String"];

const IMAGE_EXTENSIONS: [&str; 9] = [
    ".png", ".jpg", ".jpeg", ".bmp", ".gif", ".tif", ".tiff", ".webp", ".ico",
];

/// What to try, best first, for a clipboard offering `format_names`; `file_names` are the
/// copied files (CF_HDROP), only looked at when the FileDrop format is offered.
pub fn pick<F, S>(format_names: F, file_names: Option<&[S]>) -> Vec<ClipboardSource>
where
    F: IntoIterator,
    F::Item: AsRef<str>,
    S: AsRef<str>,
{
    let formats: Vec<F::Item> = format_names.into_iter().collect();
    let has = |name: &str| {
        formats
            .iter()
            .any(|f| f.as_ref().eq_ignore_ascii_case(name))
    };

    let images = [
        (
            has(PNG_FORMAT) || has(PNG_MIME_FORMAT),
            ClipboardSourceKind::Png,
        ),
        (has(DIB_V5_FORMAT), ClipboardSourceKind::DibV5),
        (has(DIB_FORMAT), ClipboardSourceKind::Dib),
        (has(BITMAP_FORMAT), ClipboardSourceKind::Bitmap),
    ];
    let files: &[S] = if has(FILE_DROP_FORMAT) {
        file_names.unwrap_or(&[])
    } else {
        &[]
    };
    let texts = [
        (
            TEXT_FORMATS.iter().any(|f| has(f)),
            ClipboardSourceKind::Text,
        ),
        (has(HTML_FORMAT), ClipboardSourceKind::Html),
        (!files.is_empty(), ClipboardSourceKind::FileList),
    ];

    images
        .into_iter()
        .filter(|(offered, _)| *offered)
        .map(|(_, kind)| ClipboardSource::new(kind))
        .chain(
            files
                .iter()
                .map(AsRef::as_ref)
                .filter(|f| is_image_file(f))
                .map(ClipboardSource::image_file),
        )
        .chain(
            texts
                .into_iter()
                .filter(|(offered, _)| *offered)
                .map(|(_, kind)| ClipboardSource::new(kind)),
        )
        .collect()
}

/// The image file `text` names when it is one full path to one (quotes around it allowed,
/// as Explorer's "Copy as path" writes it), else `None`.
pub fn image_path_in(text: &str) -> Option<&str> {
    let path = text.trim().trim_matches('"').trim();
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    if path.chars().any(is_invalid_path_char) || !is_path_fully_qualified(path) {
        return None;
    }
    is_image_file(path).then_some(path)
}

fn is_image_file(file_name: &str) -> bool {
    let extension = extension_of(file_name);
    IMAGE_EXTENSIONS
        .iter()
        .any(|e| e.eq_ignore_ascii_case(extension))
}

/// .NET's `Path.GetExtension` on Windows: from the last '.' of the last path segment, or ""
/// when there is none or the name ends with the dot.
fn extension_of(path: &str) -> &str {
    match path.rfind(['.', '\\', '/', ':']) {
        Some(i) if path[i..].starts_with('.') && i + 1 < path.len() => &path[i..],
        _ => "",
    }
}

/// .NET's `Path.GetInvalidPathChars()` on Windows: '|' and the control characters.
fn is_invalid_path_char(c: char) -> bool {
    c == '|' || (c as u32) < 32
}

/// .NET's `Path.IsPathFullyQualified` on Windows: a drive with a root ("C:\"), or a UNC or
/// device path ("\\server\share", "\\?\").
fn is_path_fully_qualified(path: &str) -> bool {
    let is_separator = |c: u8| c == b'\\' || c == b'/';
    match path.as_bytes() {
        [first, second, ..] if is_separator(*first) => *second == b'?' || is_separator(*second),
        [drive, b':', third, ..] => drive.is_ascii_alphabetic() && is_separator(*third),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    //! What a paste tries, in order, from the formats the clipboard offers: a PNG stream, then
    //! CF_DIBV5 (both keep the alpha), CF_DIB, the plain bitmap, then the copied files that
    //! look like images, then text, then HTML, and last the copied file names themselves as
    //! text. `clipboard_pin_source` goes down the list until one gives a pin.

    use super::*;

    const NO_FILES: Option<&[&str]> = None;

    fn source(kind: ClipboardSourceKind) -> ClipboardSource {
        ClipboardSource::new(kind)
    }

    #[test]
    fn an_empty_clipboard_offers_nothing() {
        assert!(pick(Vec::<String>::new(), NO_FILES).is_empty());
    }

    #[test]
    fn a_browser_image_tries_the_png_first_then_the_bitmaps() {
        let formats = [
            "Bitmap",
            "HTML Format",
            "DeviceIndependentBitmap",
            "PNG",
            "Format17",
            "UnicodeText",
        ];

        let picks = pick(formats, NO_FILES);

        assert_eq!(
            vec![
                source(ClipboardSourceKind::Png),
                source(ClipboardSourceKind::DibV5),
                source(ClipboardSourceKind::Dib),
                source(ClipboardSourceKind::Bitmap),
                source(ClipboardSourceKind::Text),
                source(ClipboardSourceKind::Html),
            ],
            picks
        );
    }

    #[test]
    fn the_png_stream_is_found_by_either_name() {
        for format in ["PNG", "png", "image/png"] {
            assert_eq!(
                vec![source(ClipboardSourceKind::Png)],
                pick([format], NO_FILES),
                "{format}"
            );
        }
    }

    #[test]
    fn copied_image_files_come_after_the_bitmaps_in_their_order() {
        let files = [r"C:\a\notes.txt", r"C:\a\shot.PNG", r"C:\a\photo.jpeg"];

        let picks = pick(["FileDrop", "Bitmap"], Some(&files[..]));

        assert_eq!(
            vec![
                source(ClipboardSourceKind::Bitmap),
                ClipboardSource::image_file(r"C:\a\shot.PNG"),
                ClipboardSource::image_file(r"C:\a\photo.jpeg"),
                source(ClipboardSourceKind::FileList),
            ],
            picks
        );
    }

    #[test]
    fn image_files_are_known_by_their_extension() {
        for file in [
            "x.png", "x.jpg", "x.jpeg", "x.bmp", "x.gif", "x.tif", "x.tiff", "x.webp", "x.ico",
        ] {
            assert!(
                pick(["FileDrop"], Some(&[file][..])).contains(&ClipboardSource::image_file(file)),
                "{file}"
            );
        }
    }

    #[test]
    fn files_that_are_not_images_paste_their_names_as_text_after_any_text() {
        let picks = pick(
            ["FileDrop", "UnicodeText"],
            Some(&[r"C:\a\report.docx"][..]),
        );

        assert_eq!(
            vec![
                source(ClipboardSourceKind::Text),
                source(ClipboardSourceKind::FileList)
            ],
            picks
        );
    }

    #[test]
    fn file_names_without_the_file_drop_format_are_ignored() {
        assert!(pick(["Shell IDList Array"], Some(&[r"C:\a\shot.png"][..])).is_empty());
    }

    #[test]
    fn an_empty_file_drop_offers_no_file_list() {
        assert!(pick(["FileDrop"], Some(&[] as &[&str])).is_empty());
    }

    #[test]
    fn text_is_found_by_any_of_its_names_once() {
        for format in ["UnicodeText", "Text", "OEMText", "System.String"] {
            let picks = pick([format, "Text"], NO_FILES);

            assert_eq!(vec![source(ClipboardSourceKind::Text)], picks, "{format}");
        }
    }

    #[test]
    fn html_alone_is_still_pasted() {
        assert_eq!(
            vec![source(ClipboardSourceKind::Html)],
            pick(["HTML Format"], NO_FILES)
        );
    }

    #[test]
    fn image_path_in_takes_one_full_path_to_an_image() {
        for (text, is_path) in [
            ("C:\\shots\\a.png", true),
            ("  \"C:\\shots\\a.webp\"  ", true),
            ("\\\\server\\share\\a.JPG", true),
            ("a.png", false), // not a full path
            ("C:\\shots\\a.txt", false),
            ("C:\\a.png\nC:\\b.png", false),
            ("see C:\\a.png", false),
        ] {
            let path = image_path_in(text);

            assert_eq!(is_path, path.is_some(), "{text:?}");
            if let Some(path) = path {
                assert!(!path.contains('"'), "{path:?}");
            }
        }
    }
}
