//! Port of `src/ScreenPaste/Output/ClipboardPinSource.cs` (the pure parts).
//!
//! Turns what the clipboard holds into a pin's content (the paste hotkey, the tray, a pin's
//! Ctrl+V): an image (a PNG stream or a DIB keeps its alpha), an image file copied in
//! Explorer or named by a copied path, a colour value as a colour card, or any other text
//! drawn as a text pin that remembers its text. `clipboard_format_picker` decides the order;
//! a source that fails to load (another app's data gone, a broken file) gives way to the
//! next.
//!
//! The Windows parts are behind two traits: [`ClipboardData`] reads the clipboard (opening
//! it with retries while another app holds it), and [`ImageDecoder`] decodes images (WIC).
//! [`resolve`] makes the decision and returns a [`ClipboardPin`]; drawing a text pin or a
//! colour card into a bitmap at the monitor's scale (C# `TextPinRenderer`) stays with the
//! app.

use std::sync::Arc;

use crate::color::Color;
use crate::image::{BgraImage, premultiply};
use crate::output::clipboard_format_picker::{
    self as picker, ClipboardSource, ClipboardSourceKind,
};

const FILE_HEADER_SIZE: usize = 14;
/// BITMAPINFOHEADER; V4 and V5 carry their masks inside.
const INFO_HEADER_SIZE: usize = 40;
/// BITMAPV5HEADER.
const MAX_HEADER_SIZE: usize = 124;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHA_BITFIELDS: u32 = 6;
const FRAGMENT_START: &str = "<!--StartFragment-->";
const FRAGMENT_END: &str = "<!--EndFragment-->";
/// How the copied file names are joined into a text pin (C# `Environment.NewLine`).
const FILE_LIST_SEPARATOR: &str = "\r\n";

/// What the clipboard becomes as a pin. The app draws [`Color`](Self::Color) and
/// [`Text`](Self::Text) into a bitmap for the monitor's scale and keeps the text with it.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipboardPin {
    /// An image, shown as it is; there is no text to keep.
    Image(Arc<BgraImage>),
    /// A colour value, shown as a colour card; the pin keeps the text, trimmed.
    Color { color: Color, text: String },
    /// Any other text, drawn as a text pin that keeps the text whole.
    Text(String),
}

impl ClipboardPin {
    /// The text the pin was made from, which can be copied back out.
    pub fn source_text(&self) -> Option<&str> {
        match self {
            ClipboardPin::Image(_) => None,
            ClipboardPin::Color { text, .. } | ClipboardPin::Text(text) => Some(text),
        }
    }
}

/// The clipboard as [`resolve`] reads it. Another app's data can be gone, or refuse a
/// format, by the time it is read: every read may give `None`.
pub trait ClipboardData {
    /// The format names offered, by WPF's names ("PNG", "Format17",
    /// "DeviceIndependentBitmap", "Bitmap", "FileDrop", "UnicodeText", "HTML Format" ...).
    fn formats(&self) -> Vec<String>;
    /// The copied files (CF_HDROP); only asked for when "FileDrop" is offered.
    fn file_drop(&self) -> Option<Vec<String>>;
    /// The bytes of a stream format: a PNG stream ("PNG", "image/png") or a packed DIB
    /// ("Format17" for CF_DIBV5, "DeviceIndependentBitmap" for CF_DIB).
    fn stream(&self, format: &str) -> Option<Vec<u8>>;
    /// CF_BITMAP through the system's own conversion, copied so the clipboard's handle can
    /// go.
    fn bitmap(&self) -> Option<Arc<BgraImage>>;
    /// The plain text: CF_UNICODETEXT, else CF_TEXT.
    fn text(&self) -> Option<String>;
    /// CF_HTML as its raw text (header and all).
    fn html(&self) -> Option<String>;
}

/// Image decoding for [`resolve`] (WIC on Windows). A malformed or unsupported image gives
/// `None`.
pub trait ImageDecoder {
    /// The first frame of an encoded image (a PNG stream, or a BMP file built by
    /// [`bmp_file_from_dib`]) with straight alpha.
    fn decode(&self, encoded: &[u8]) -> Option<DecodedImage>;
    /// An image file, as `ImageLoader.TryLoad` loads it.
    fn load_file(&self, path: &str) -> Option<Arc<BgraImage>>;
}

/// A decoded frame before it becomes a pin: straight (not premultiplied) BGRA rows, packed,
/// and whether the source format carries alpha at all (a 24- or 32-bit BMP without an alpha
/// mask does not, and its fourth byte is padding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub straight_bgra: Vec<u8>,
    pub has_alpha: bool,
}

impl DecodedImage {
    /// The pixels premultiplied, or opaque when the format has no alpha; `None` when the
    /// buffer does not match the size.
    pub fn into_image(self) -> Option<BgraImage> {
        if !self.has_alpha {
            return self.into_opaque();
        }
        let pixels = self
            .straight_bgra
            .chunks_exact(4)
            .flat_map(|px| premultiply(Color::from_argb(px[3], px[2], px[1], px[0])))
            .collect();
        BgraImage::from_pixels(self.width, self.height, pixels)
    }

    /// The colour channels as they are, every alpha 255.
    fn into_opaque(self) -> Option<BgraImage> {
        let mut image = BgraImage::from_pixels(self.width, self.height, self.straight_bgra)?;
        image.make_opaque();
        Some(image)
    }
}

/// What the clipboard (`data`) holds as a pin, or `None`: nothing a pin can show.
/// `parse_color` reads a colour value out of text (`ColorText.TryParse`).
pub fn resolve<D, I, P>(data: &D, decoder: &I, parse_color: P) -> Option<ClipboardPin>
where
    D: ClipboardData + ?Sized,
    I: ImageDecoder + ?Sized,
    P: Fn(&str) -> Option<Color>,
{
    let formats = data.formats();
    let files = formats
        .iter()
        .any(|f| f.eq_ignore_ascii_case(picker::FILE_DROP_FORMAT))
        .then(|| data.file_drop())
        .flatten();
    picker::pick(&formats, files.as_deref())
        .iter()
        .find_map(|source| load(data, decoder, &parse_color, source, files.as_deref()))
}

fn load<D, I, P>(
    data: &D,
    decoder: &I,
    parse_color: &P,
    source: &ClipboardSource,
    files: Option<&[String]>,
) -> Option<ClipboardPin>
where
    D: ClipboardData + ?Sized,
    I: ImageDecoder + ?Sized,
    P: Fn(&str) -> Option<Color>,
{
    let image = |image: Option<BgraImage>| image.map(|i| ClipboardPin::Image(Arc::new(i)));
    match source.kind {
        ClipboardSourceKind::Png => image(
            data.stream(picker::PNG_FORMAT)
                .or_else(|| data.stream(picker::PNG_MIME_FORMAT))
                .and_then(|png| decoder.decode(&png))
                .and_then(DecodedImage::into_image),
        ),
        ClipboardSourceKind::DibV5 => image(
            data.stream(picker::DIB_V5_FORMAT)
                .and_then(|dib| decode_dib(&dib, decoder)),
        ),
        ClipboardSourceKind::Dib => image(
            data.stream(picker::DIB_FORMAT)
                .and_then(|dib| decode_dib(&dib, decoder)),
        ),
        ClipboardSourceKind::Bitmap => data.bitmap().map(ClipboardPin::Image),
        ClipboardSourceKind::ImageFile => source
            .file_name
            .as_deref()
            .and_then(|f| decoder.load_file(f))
            .map(ClipboardPin::Image),
        ClipboardSourceKind::Text => from_text(data.text(), decoder, parse_color),
        ClipboardSourceKind::Html => from_text(
            data.html().map(|html| html_to_text(&html)),
            decoder,
            parse_color,
        ),
        ClipboardSourceKind::FileList => from_text(
            files
                .filter(|f| !f.is_empty())
                .map(|f| f.join(FILE_LIST_SEPARATOR)),
            decoder,
            parse_color,
        ),
    }
}

/// Text as a pin: a path to an image file pins the image, a colour value a colour card,
/// anything else the text itself. The pin keeps the text either way but the image.
fn from_text<I, P>(text: Option<String>, decoder: &I, parse_color: &P) -> Option<ClipboardPin>
where
    I: ImageDecoder + ?Sized,
    P: Fn(&str) -> Option<Color>,
{
    let text = text.filter(|t| !t.trim().is_empty())?;
    if let Some(image) = picker::image_path_in(&text).and_then(|path| decoder.load_file(path)) {
        return Some(ClipboardPin::Image(image));
    }
    if let Some(color) = parse_color(&text) {
        return Some(ClipboardPin::Color {
            color,
            text: text.trim().to_owned(),
        });
    }
    Some(ClipboardPin::Text(text))
}

// ------------------------------------------------------------------ images ---

/// CF_DIB or CF_DIBV5 as an image, through a BMP file the decoder reads. A DIBV5 whose alpha
/// is zero everywhere (Windows makes one from a plain bitmap) is shown opaque, not
/// invisible.
pub fn decode_dib<I: ImageDecoder + ?Sized>(dib: &[u8], decoder: &I) -> Option<BgraImage> {
    let decoded = decoder.decode(&bmp_file_from_dib(dib)?)?;
    if decoded.has_alpha && is_fully_transparent(&decoded.straight_bgra) {
        decoded.into_opaque()
    } else {
        decoded.into_image()
    }
}

/// A BMP file around a packed DIB (what CF_DIB and CF_DIBV5 hold): the 14-byte file header,
/// whose pixel offset points past the info header, the bit masks that follow a plain
/// BITMAPINFOHEADER, and the colour table. `None` when the header does not add up.
pub fn bmp_file_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < INFO_HEADER_SIZE {
        return None;
    }
    let header_size = usize::try_from(read_i32(dib, 0)).ok()?;
    if !(INFO_HEADER_SIZE..=MAX_HEADER_SIZE).contains(&header_size) || header_size > dib.len() {
        return None;
    }

    let bit_count = read_u16(dib, 14);
    let compression = read_u32(dib, 16);
    let colors_used = read_u32(dib, 32);
    let masks: u64 = match compression {
        _ if header_size != INFO_HEADER_SIZE => 0,
        BI_BITFIELDS => 12,
        BI_ALPHA_BITFIELDS => 16,
        _ => 0,
    };
    let colors: u64 = match (colors_used, bit_count) {
        (0, 1..=8) => 1 << bit_count,
        (0, _) => 0,
        (used, _) => u64::from(used),
    };
    let pixel_start = header_size as u64 + masks + colors * 4;
    if pixel_start > dib.len() as u64 {
        return None;
    }

    let file_len = FILE_HEADER_SIZE + dib.len();
    let mut file = Vec::with_capacity(file_len);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(file_len as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&((FILE_HEADER_SIZE as u64 + pixel_start) as u32).to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// Whether every pixel of BGRA `bgra` has zero alpha (and there is one).
pub fn is_fully_transparent(bgra: &[u8]) -> bool {
    bgra.len() >= 4 && bgra.iter().skip(3).step_by(4).all(|&a| a == 0)
}

fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn read_i32(bytes: &[u8], at: usize) -> i32 {
    read_u32(bytes, at) as i32
}

// -------------------------------------------------------------------- text ---

/// CF_HTML as plain text: the copied fragment, with line breaks where blocks end and no
/// tags, scripts or styles.
pub fn html_to_text(cf_html: &str) -> String {
    let start = find_ignore_ascii_case(cf_html, FRAGMENT_START);
    let end = find_ignore_ascii_case(cf_html, FRAGMENT_END);
    let html = match (start, end) {
        (Some(start), Some(end)) if end > start => &cf_html[start + FRAGMENT_START.len()..end],
        // No fragment marks: at least skip the CF_HTML header.
        _ if starts_with_ignore_ascii_case(cf_html, "Version:") => {
            cf_html.find('<').map_or(cf_html, |tag| &cf_html[tag..])
        }
        _ => cf_html,
    };

    let html = replace_tags(html, hidden_element_len, "");
    let html = collapse_whitespace(&html); // as a browser collapses it
    let html = replace_tags(&html, line_break_len, "\n");
    let html = replace_tags(&html, |tag| tag.find('>').map(|gt| gt + 1), "");
    let text = html_decode(&html).replace("\r\n", "\n");
    text.split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` with every match of a pattern that starts at a '<' replaced, scanning left to
/// right as a regex replace does: `match_len` gets the text from a '<' on and gives the
/// length of the match there, if any.
fn replace_tags(
    text: &str,
    match_len: impl Fn(&str) -> Option<usize>,
    replacement: &str,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        match match_len(&rest[lt..]) {
            Some(len) => {
                out.push_str(replacement);
                rest = &rest[lt + len..];
            }
            None => {
                out.push('<');
                rest = &rest[lt + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `<(script|style)\b[^>]*>.*?</\1\s*>`, ignoring case, across lines.
fn hidden_element_len(tag: &str) -> Option<usize> {
    let after = &tag[1..];
    let name = ["script", "style"]
        .into_iter()
        .find(|n| starts_with_ignore_ascii_case(after, n))?;
    let rest = &after[name.len()..];
    if rest.chars().next().is_some_and(is_word_char) {
        return None;
    }
    let open_end = rest.find('>')? + 1;
    let close_end = closing_tag_end(&rest[open_end..], name)?;
    Some(1 + name.len() + open_end + close_end)
}

/// The end of the first `</name\s*>` in `body`.
fn closing_tag_end(body: &str, name: &str) -> Option<usize> {
    body.match_indices("</").find_map(|(at, _)| {
        let after = &body[at + 2..];
        if !starts_with_ignore_ascii_case(after, name) {
            return None;
        }
        let tail = &after[name.len()..];
        let spaces = tail.len() - tail.trim_start().len();
        tail[spaces..]
            .starts_with('>')
            .then_some(at + 2 + name.len() + spaces + 1)
    })
}

/// `<(br\b[^>]*|/(p|div|li|tr|h[1-6]|table|ul|ol)\s*)>`, ignoring case.
fn line_break_len(tag: &str) -> Option<usize> {
    const BLOCKS: [&str; 13] = [
        "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "table", "ul", "ol",
    ];
    let after = &tag[1..];
    if starts_with_ignore_ascii_case(after, "br") {
        let rest = &after[2..];
        if !rest.chars().next().is_some_and(is_word_char) {
            if let Some(gt) = rest.find('>') {
                return Some(3 + gt + 1);
            }
        }
    }
    let rest = after.strip_prefix('/')?;
    BLOCKS.into_iter().find_map(|name| {
        if !starts_with_ignore_ascii_case(rest, name) {
            return None;
        }
        let tail = &rest[name.len()..];
        let spaces = tail.len() - tail.trim_start().len();
        tail[spaces..]
            .starts_with('>')
            .then_some(2 + name.len() + spaces + 1)
    })
}

/// Every run of whitespace as one space (`\s+` to " ").
fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// A regex word character (`\w`).
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// HTML character references decoded as .NET's `WebUtility.HtmlDecode` does: `&name;` and
/// `&#NNN;` / `&#xHH;`, each up to the next ';' unless another '&' comes first; one it does
/// not know is left as it is.
fn html_decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        match after.find([';', '&']) {
            Some(end) if end > 0 && after[end..].starts_with(';') => {
                let entity = &after[..end];
                match decode_entity(entity) {
                    Some(c) => out.push(c),
                    None => {
                        out.push('&');
                        out.push_str(entity);
                        out.push(';');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity(entity: &str) -> Option<char> {
    if let Some(number) = entity.strip_prefix('#').filter(|n| !n.is_empty()) {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse::<u32>().ok()?,
        };
        return char::from_u32(value);
    }
    named_entity(entity)
}

/// The HTML 4 Latin-1 entities, U+00A0 to U+00FF in order.
const LATIN1_ENTITIES: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

/// The named entities known here (case-sensitive, as in HTML): the markup ones, Latin-1, and
/// the common punctuation, arrows and symbols. Greek letters and the rarer mathematical
/// symbols of HTML 4 are not among them and stay as text.
fn named_entity(name: &str) -> Option<char> {
    let code = match name {
        "quot" => 34,
        "amp" => 38,
        "apos" => 39,
        "lt" => 60,
        "gt" => 62,
        "OElig" => 338,
        "oelig" => 339,
        "Scaron" => 352,
        "scaron" => 353,
        "Yuml" => 376,
        "fnof" => 402,
        "circ" => 710,
        "tilde" => 732,
        "ensp" => 8194,
        "emsp" => 8195,
        "thinsp" => 8201,
        "zwnj" => 8204,
        "zwj" => 8205,
        "lrm" => 8206,
        "rlm" => 8207,
        "ndash" => 8211,
        "mdash" => 8212,
        "lsquo" => 8216,
        "rsquo" => 8217,
        "sbquo" => 8218,
        "ldquo" => 8220,
        "rdquo" => 8221,
        "bdquo" => 8222,
        "dagger" => 8224,
        "Dagger" => 8225,
        "bull" => 8226,
        "hellip" => 8230,
        "permil" => 8240,
        "prime" => 8242,
        "Prime" => 8243,
        "lsaquo" => 8249,
        "rsaquo" => 8250,
        "oline" => 8254,
        "frasl" => 8260,
        "euro" => 8364,
        "trade" => 8482,
        "larr" => 8592,
        "uarr" => 8593,
        "rarr" => 8594,
        "darr" => 8595,
        "harr" => 8596,
        "minus" => 8722,
        "infin" => 8734,
        "asymp" => 8776,
        "ne" => 8800,
        "le" => 8804,
        "ge" => 8805,
        _ => {
            let index = LATIN1_ENTITIES.iter().position(|&e| e == name)?;
            0xA0 + index as u32
        }
    };
    char::from_u32(code)
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests {
    //! The clipboard's raw formats as a pin can take them: a CF_DIB / CF_DIBV5 block becomes
    //! a BMP file the decoder can read (the file header points past the info header, the bit
    //! masks and the colour table), a DIBV5 whose alpha is all zero is shown opaque rather
    //! than invisible, and CF_HTML becomes its plain text. Then the whole decision, over a
    //! fake clipboard and a fake decoder standing in for WIC.

    use super::*;

    /// A bottom-up DIB of `width` x 1 with the given header.
    fn dib(
        header_size: i32,
        bit_count: u16,
        compression: u32,
        colors_used: u32,
        width: i32,
        extra: usize,
    ) -> Vec<u8> {
        let stride = ((width * i32::from(bit_count) + 31) / 32 * 4) as usize;
        let mut dib = vec![0u8; header_size as usize + extra + stride];
        dib[0..4].copy_from_slice(&header_size.to_le_bytes());
        dib[4..8].copy_from_slice(&width.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&bit_count.to_le_bytes());
        dib[16..20].copy_from_slice(&compression.to_le_bytes());
        dib[32..36].copy_from_slice(&colors_used.to_le_bytes());
        dib
    }

    fn pixel_offset(file: &[u8]) -> usize {
        read_i32(file, 10) as usize
    }

    // ---------------------------------------------------------------- DIB to BMP ---

    #[test]
    fn a_32_bit_dib_gets_a_file_header_pointing_past_the_info_header() {
        let dib = dib(40, 32, 0, 0, 2, 0);

        let file = bmp_file_from_dib(&dib).unwrap();

        assert_eq!(b'B', file[0]);
        assert_eq!(b'M', file[1]);
        assert_eq!((FILE_HEADER_SIZE + dib.len()) as i32, read_i32(&file, 2));
        assert_eq!(FILE_HEADER_SIZE + 40, pixel_offset(&file));
        assert_eq!(&dib[..], &file[FILE_HEADER_SIZE..]);
    }

    #[test]
    fn bitfields_after_a_plain_info_header_are_skipped_too() {
        let file = bmp_file_from_dib(&dib(40, 32, 3, 0, 2, 12)).unwrap();

        assert_eq!(FILE_HEADER_SIZE + 40 + 12, pixel_offset(&file));
    }

    #[test]
    fn a_v5_header_carries_its_masks_inside() {
        let file = bmp_file_from_dib(&dib(124, 32, 3, 0, 2, 0)).unwrap();

        assert_eq!(FILE_HEADER_SIZE + 124, pixel_offset(&file));
    }

    #[test]
    fn an_8_bit_dib_skips_its_colour_table() {
        let full = bmp_file_from_dib(&dib(40, 8, 0, 0, 4, 256 * 4)).unwrap();
        let used = bmp_file_from_dib(&dib(40, 8, 0, 16, 4, 16 * 4)).unwrap();

        assert_eq!(FILE_HEADER_SIZE + 40 + 256 * 4, pixel_offset(&full));
        assert_eq!(FILE_HEADER_SIZE + 40 + 16 * 4, pixel_offset(&used));
    }

    #[test]
    fn a_malformed_dib_is_turned_away() {
        for header_size in [0i32, 8, 4096] {
            let mut dib = vec![0u8; 64];
            dib[0..4].copy_from_slice(&header_size.to_le_bytes());

            assert_eq!(None, bmp_file_from_dib(&dib), "header size {header_size}");
        }
    }

    #[test]
    fn a_dib_too_short_for_its_colour_table_is_turned_away() {
        let dib = dib(40, 8, 0, 0, 4, 0); // claims 256 colours, has none

        assert_eq!(None, bmp_file_from_dib(&dib));
    }

    #[test]
    fn a_real_dib_decodes_through_the_bmp_file() {
        let mut dib = dib(40, 32, 0, 0, 2, 0);
        dib[40..43].copy_from_slice(&[0xFC, 0xA9, 0x3D]); // first pixel, BGR

        let image = decode_dib(&dib, &FakeDecoder).unwrap();

        assert_eq!((2, 1), (image.width(), image.height()));
        assert_eq!(&[0xFC, 0xA9, 0x3D, 0xFF], &image.pixels()[..4]);
    }

    // ---------------------------------------------------------------- alpha ---

    #[test]
    fn pixels_with_no_alpha_at_all_are_fully_transparent() {
        assert!(is_fully_transparent(&[1, 2, 3, 0, 4, 5, 6, 0]));
    }

    #[test]
    fn one_opaque_pixel_is_not_fully_transparent() {
        assert!(!is_fully_transparent(&[1, 2, 3, 0, 4, 5, 6, 1]));
        assert!(!is_fully_transparent(&[]));
    }

    // ---------------------------------------------------------------- HTML ---

    #[test]
    fn html_takes_the_fragment_as_plain_text() {
        let cf_html = "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000200\r\n\
            <html><body><!--StartFragment--><b>Hello</b> &amp; <i>bye</i><!--EndFragment--></body></html>";

        assert_eq!("Hello & bye", html_to_text(cf_html));
    }

    #[test]
    fn html_keeps_lines_and_drops_markup() {
        for (html, expected) in [
            ("<p>one</p><p>two</p>", "one\ntwo"),
            ("a<br>b<br/>c", "a\nb\nc"),
            ("<style>p { color: red }</style>text", "text"),
            ("<script>alert(1)</script>safe", "safe"),
            ("<ul><li>x</li><li>y</li></ul>", "x\ny"),
            ("&lt;tag&gt; &quot;q&quot;", "<tag> \"q\""),
            ("", ""),
        ] {
            assert_eq!(expected, html_to_text(html), "{html:?}");
        }
    }

    // ---------------------------------------------------------------- resolve ---

    /// What the fake decoder reads as a PNG stream: a 2x1 image, #3DA9FC then white.
    const FAKE_PNG: &[u8] = b"\x89PNG fake";

    fn two_pixels() -> DecodedImage {
        DecodedImage {
            width: 2,
            height: 1,
            straight_bgra: vec![0xFC, 0xA9, 0x3D, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
            has_alpha: true,
        }
    }

    /// Stands in for WIC: [`FAKE_PNG`] as a PNG, uncompressed 32-bit BMP files as they are
    /// (alpha only with a V3+ header whose alpha mask is set), and `.png` files.
    struct FakeDecoder;

    impl ImageDecoder for FakeDecoder {
        fn decode(&self, encoded: &[u8]) -> Option<DecodedImage> {
            if encoded == FAKE_PNG {
                return Some(two_pixels());
            }
            if !encoded.starts_with(b"BM") || read_u16(encoded, 28) != 32 {
                return None;
            }
            let offset = pixel_offset(encoded);
            let header_size = read_u32(encoded, 14) as usize;
            let (width, height) = (read_i32(encoded, 18) as u32, read_i32(encoded, 22) as u32);
            let has_alpha = header_size >= 56 && read_u32(encoded, 14 + 52) != 0;
            let stride = width as usize * 4;
            let rows = encoded.get(offset..offset + stride * height as usize)?;
            let straight_bgra = rows.chunks(stride).rev().flatten().copied().collect();
            Some(DecodedImage {
                width,
                height,
                straight_bgra,
                has_alpha,
            })
        }

        fn load_file(&self, path: &str) -> Option<Arc<BgraImage>> {
            path.to_ascii_lowercase()
                .ends_with(".png")
                .then(|| Arc::new(two_pixels().into_image().unwrap()))
        }
    }

    /// A clipboard holding what the test puts on it, offering the formats that go with it.
    #[derive(Default)]
    struct FakeClipboard {
        streams: Vec<(&'static str, Vec<u8>)>,
        bitmap: Option<Arc<BgraImage>>,
        text: Option<String>,
        html: Option<String>,
        files: Option<Vec<String>>,
        other_formats: Vec<&'static str>,
    }

    impl ClipboardData for FakeClipboard {
        fn formats(&self) -> Vec<String> {
            let offered = [
                (self.bitmap.is_some(), picker::BITMAP_FORMAT),
                (self.text.is_some(), "UnicodeText"),
                (self.html.is_some(), picker::HTML_FORMAT),
                (self.files.is_some(), picker::FILE_DROP_FORMAT),
            ];
            self.streams
                .iter()
                .map(|(name, _)| *name)
                .chain(offered.into_iter().filter(|(on, _)| *on).map(|(_, f)| f))
                .chain(self.other_formats.iter().copied())
                .map(str::to_owned)
                .collect()
        }

        fn file_drop(&self) -> Option<Vec<String>> {
            self.files.clone()
        }

        fn stream(&self, format: &str) -> Option<Vec<u8>> {
            self.streams
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(format))
                .map(|(_, bytes)| bytes.clone())
        }

        fn bitmap(&self) -> Option<Arc<BgraImage>> {
            self.bitmap.clone()
        }

        fn text(&self) -> Option<String> {
            self.text.clone()
        }

        fn html(&self) -> Option<String> {
            self.html.clone()
        }
    }

    /// Stands in for `ColorText.TryParse`: "#RRGGBB", blanks around it allowed.
    fn parse_color(text: &str) -> Option<Color> {
        let hex = text.trim().strip_prefix('#').filter(|h| h.len() == 6)?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(Color::from_rgb(
            (value >> 16) as u8,
            (value >> 8) as u8,
            value as u8,
        ))
    }

    fn resolve_fake(clipboard: &FakeClipboard) -> Option<ClipboardPin> {
        resolve(clipboard, &FakeDecoder, parse_color)
    }

    fn first_pixel(pin: &ClipboardPin) -> [u8; 4] {
        match pin {
            ClipboardPin::Image(image) => image.pixels()[..4].try_into().unwrap(),
            other => panic!("expected an image, got {other:?}"),
        }
    }

    fn image_width(pin: Option<&ClipboardPin>) -> Option<u32> {
        match pin {
            Some(ClipboardPin::Image(image)) => Some(image.width()),
            _ => None,
        }
    }

    #[test]
    fn resolve_a_png_stream_pins_the_image() {
        let clipboard = FakeClipboard {
            streams: vec![(picker::PNG_FORMAT, FAKE_PNG.to_vec())],
            text: Some("ignored: the image comes first".to_owned()),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard).unwrap();

        assert_eq!(Some(2), image_width(Some(&content)));
        assert_eq!(None, content.source_text());
        assert_eq!([0xFC, 0xA9, 0x3D, 0xFF], first_pixel(&content));
    }

    #[test]
    fn resolve_a_broken_png_stream_falls_back_to_the_text() {
        let clipboard = FakeClipboard {
            streams: vec![(picker::PNG_FORMAT, vec![1, 2, 3])],
            text: Some("plain words".to_owned()),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(
            Some("plain words"),
            content.as_ref().and_then(ClipboardPin::source_text)
        );
    }

    #[test]
    fn resolve_a_dib_pins_the_image() {
        let mut dib = dib(40, 32, 0, 0, 2, 0);
        dib[40..43].copy_from_slice(&[0xFC, 0xA9, 0x3D]);
        let clipboard = FakeClipboard {
            streams: vec![(picker::DIB_FORMAT, dib)],
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard).unwrap();

        assert_eq!([0xFC, 0xA9, 0x3D, 0xFF], first_pixel(&content));
    }

    #[test]
    fn resolve_a_dib_v5_with_no_alpha_is_shown_opaque() {
        // A V5 header with BI_BITFIELDS and an alpha mask, every alpha byte zero.
        let mut dib = dib(124, 32, 3, 0, 2, 0);
        dib[40..44].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        dib[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib[48..52].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        dib[52..56].copy_from_slice(&0xFF00_0000u32.to_le_bytes());
        dib[124..127].copy_from_slice(&[0xFC, 0xA9, 0x3D]);
        let clipboard = FakeClipboard {
            streams: vec![(picker::DIB_V5_FORMAT, dib)],
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard).unwrap();

        assert_eq!([0xFC, 0xA9, 0x3D, 0xFF], first_pixel(&content));
    }

    #[test]
    fn resolve_a_bitmap_pins_it() {
        let bitmap = Arc::new(two_pixels().into_image().unwrap());
        let clipboard = FakeClipboard {
            bitmap: Some(Arc::clone(&bitmap)),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard).unwrap();

        assert_eq!([0xFC, 0xA9, 0x3D, 0xFF], first_pixel(&content));
    }

    #[test]
    fn resolve_a_copied_image_file_pins_the_image() {
        let clipboard = FakeClipboard {
            files: Some(vec![r"C:\temp\sp-test.png".to_owned()]),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(Some(2), image_width(content.as_ref()));
        assert_eq!(None, content.as_ref().and_then(ClipboardPin::source_text));
    }

    #[test]
    fn resolve_a_copied_path_to_an_image_pins_the_image() {
        let clipboard = FakeClipboard {
            text: Some("\"C:\\temp\\sp-test.png\"".to_owned()),
            ..FakeClipboard::default()
        };

        assert_eq!(Some(2), image_width(resolve_fake(&clipboard).as_ref()));
    }

    #[test]
    fn resolve_files_that_are_not_images_pin_their_names() {
        let clipboard = FakeClipboard {
            files: Some(vec![
                r"C:\docs\report.docx".to_owned(),
                r"C:\docs\notes.txt".to_owned(),
            ]),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(
            Some("C:\\docs\\report.docx\r\nC:\\docs\\notes.txt"),
            content.as_ref().and_then(ClipboardPin::source_text)
        );
    }

    #[test]
    fn resolve_a_colour_value_pins_a_colour_card_that_keeps_the_text() {
        let clipboard = FakeClipboard {
            text: Some("  #3DA9FC\r\n".to_owned()),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(
            Some(ClipboardPin::Color {
                color: Color::from_rgb(0x3D, 0xA9, 0xFC),
                text: "#3DA9FC".to_owned()
            }),
            content
        );
    }

    #[test]
    fn resolve_text_pins_the_text_and_keeps_it_whole() {
        let clipboard = FakeClipboard {
            text: Some("第一行\r\nsecond line".to_owned()),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(
            Some(ClipboardPin::Text("第一行\r\nsecond line".to_owned())),
            content
        );
    }

    #[test]
    fn resolve_html_alone_pins_its_text() {
        let clipboard = FakeClipboard {
            html: Some("<p>Hello</p><p>world</p>".to_owned()),
            ..FakeClipboard::default()
        };

        let content = resolve_fake(&clipboard);

        assert_eq!(
            Some("Hello\nworld"),
            content.as_ref().and_then(ClipboardPin::source_text)
        );
    }

    #[test]
    fn resolve_blank_text_pins_nothing() {
        for text in ["", "   \r\n "] {
            let clipboard = FakeClipboard {
                text: Some(text.to_owned()),
                ..FakeClipboard::default()
            };

            assert_eq!(None, resolve_fake(&clipboard), "{text:?}");
        }
    }

    #[test]
    fn resolve_nothing_pinnable_pins_nothing() {
        let clipboard = FakeClipboard {
            other_formats: vec!["Some Private Format"],
            ..FakeClipboard::default()
        };

        assert_eq!(None, resolve_fake(&clipboard));
    }

    // ---------------------------------------------------------------- decoded images ---

    #[test]
    fn a_decoded_image_with_alpha_is_premultiplied() {
        let decoded = DecodedImage {
            width: 1,
            height: 1,
            straight_bgra: vec![0, 0, 255, 128],
            has_alpha: true,
        };

        assert_eq!(&[0, 0, 128, 128], decoded.into_image().unwrap().pixels());
    }

    #[test]
    fn a_decoded_image_without_alpha_is_opaque() {
        let decoded = DecodedImage {
            width: 1,
            height: 1,
            straight_bgra: vec![10, 20, 30, 0],
            has_alpha: false,
        };

        assert_eq!(&[10, 20, 30, 255], decoded.into_image().unwrap().pixels());
    }
}
