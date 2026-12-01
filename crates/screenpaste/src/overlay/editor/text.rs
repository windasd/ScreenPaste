//! The text tool's box (C# `PlaceText`, `CommitActiveText`, `CaptureOverlayWindow.TextEdit.cs`):
//! a click places a box that takes typing (the IME too), with a caret the arrows, Home and
//! End move; Backspace and Delete erase, Shift+Enter starts a line, Esc or Enter finish it. A
//! double-click on a text types it again, its words and look as they were; finishing it is one
//! undo step, and emptying it removes it, which undo brings back.

use screenpaste_core::editor::annotation::{Annotation, AnnotationKind, TextStyle};
use screenpaste_core::geom::{Point, Rect, Size};
use screenpaste_core::input::key::Key;

use super::Editor;
use crate::gfx::paint::{Font, caret_position, measure_text};

/// The box's padding around the text, as the C# TextBox had.
const BOX_PAD: f64 = 3.0;
/// The narrowest the box is (C# `MinWidth = 40`).
const MIN_BOX_WIDTH: f64 = 40.0;

/// Text being typed, committed as a text annotation when done.
pub(in crate::overlay) struct TextEdit {
    pub origin: Point,
    pub text: String,
    /// The caret, as a char index into `text`.
    pub caret: usize,
    pub style: TextStyle,
    /// The annotation being typed again (double-click), with its index, put back on commit.
    pub replacing: Option<(usize, Annotation)>,
}

impl TextEdit {
    fn font(&self) -> Font<'_> {
        font_of(&self.style)
    }

    /// The laid-out size of the text (a space when empty, so the box has a height).
    pub fn size(&self) -> Size {
        let shown = if self.text.is_empty() {
            " "
        } else {
            &self.text
        };
        let s = measure_text(shown, &self.font());
        Size::new(s.width.max(2.0), s.height)
    }

    /// The box drawn around the text.
    pub fn bounds(&self) -> Rect {
        let s = self.size();
        Rect::new(
            self.origin.x - BOX_PAD,
            self.origin.y - BOX_PAD,
            (s.width + 2.0 * BOX_PAD).max(MIN_BOX_WIDTH),
            s.height + 2.0 * BOX_PAD,
        )
    }

    pub fn contains(&self, p: Point) -> bool {
        self.bounds().contains(p)
    }

    /// The caret's top and height, overlay-local.
    pub fn caret(&self) -> (Point, f64) {
        let utf16: usize = self
            .text
            .chars()
            .take(self.caret)
            .map(char::len_utf16)
            .sum();
        let (at, height) = caret_position(&self.text, &self.font(), utf16);
        (
            Point::new(self.origin.x + at.x, self.origin.y + at.y),
            height,
        )
    }

    fn byte_at(&self, char_index: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_index)
            .map_or(self.text.len(), |(i, _)| i)
    }

    fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    /// Insert `s` at the caret.
    pub fn insert(&mut self, s: &str) {
        let at = self.byte_at(self.caret);
        let clean: String = s
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        self.text.insert_str(at, &clean);
        self.caret += clean.chars().count();
    }

    /// A key the box handles itself; false leaves it to the overlay.
    pub fn key(&mut self, key: Key, shift: bool) -> bool {
        match key {
            Key::Back => {
                if self.caret > 0 {
                    let at = self.byte_at(self.caret - 1);
                    self.text.remove(at);
                    self.caret -= 1;
                }
            }
            Key::Delete => {
                if self.caret < self.char_count() {
                    let at = self.byte_at(self.caret);
                    self.text.remove(at);
                }
            }
            Key::Left => self.caret = self.caret.saturating_sub(1),
            Key::Right => self.caret = (self.caret + 1).min(self.char_count()),
            Key::Home => self.caret = self.line_start(),
            Key::End => self.caret = self.line_end(),
            Key::Return if shift => self.insert("\n"),
            _ => return false,
        }
        true
    }

    fn line_start(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        chars[..self.caret.min(chars.len())]
            .iter()
            .rposition(|c| *c == '\n')
            .map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        chars[self.caret.min(chars.len())..]
            .iter()
            .position(|c| *c == '\n')
            .map_or(chars.len(), |i| self.caret + i)
    }

    /// The text as the annotation it becomes.
    pub fn annotation(&self) -> Annotation {
        Annotation::new(AnnotationKind::Text {
            origin: self.origin,
            text: self.text.clone(),
            style: self.style.clone(),
            size: self.size(),
        })
    }
}

/// The DirectWrite font of a text style.
pub(in crate::overlay) fn font_of(style: &TextStyle) -> Font<'_> {
    Font {
        family: &style.font,
        size: style.size,
        bold: style.bold,
        italic: style.italic,
        strikethrough: style.strikethrough,
    }
}

/// `a`'s laid-out size, as the renderer measures it.
pub(in crate::overlay) fn measured(a: Annotation) -> Annotation {
    match a.kind {
        AnnotationKind::Text {
            origin,
            text,
            style,
            ..
        } => {
            let shown = if text.is_empty() { " " } else { &text };
            let s = measure_text(shown, &font_of(&style));
            Annotation {
                id: a.id,
                kind: AnnotationKind::Text {
                    origin,
                    size: Size::new(s.width.max(2.0), s.height),
                    text,
                    style,
                },
            }
        }
        kind => Annotation { id: a.id, kind },
    }
}

impl Editor {
    /// A click with the text tool: a new box there, in the tool's look.
    pub fn start_text(&mut self, at: Point) {
        self.commit_text();
        self.text = Some(TextEdit {
            origin: at,
            text: String::new(),
            caret: 0,
            style: self.tool_text_style(),
            replacing: None,
        });
    }

    /// A double-click on text: type it again, with the text tool.
    pub fn reopen_text(&mut self, id: screenpaste_core::editor::annotation::AnnotationId) {
        self.deselect();
        self.commit_text();
        self.finish_strip();
        self.tool = screenpaste_core::editor::tool_kind::ToolKind::Text;
        let Some(index) = self.doc.index_of(id) else {
            return;
        };
        let old = self.doc.list.remove(index);
        let AnnotationKind::Text {
            origin,
            text,
            style,
            ..
        } = &old.kind
        else {
            self.doc.list.insert(index, old);
            return;
        };
        self.text = Some(TextEdit {
            origin: *origin,
            caret: text.chars().count(),
            text: text.clone(),
            style: style.clone(),
            replacing: Some((index, old.clone())),
        });
    }

    /// A typed character (WM_CHAR) while the box is open.
    pub fn type_char(&mut self, c: char) {
        if let Some(t) = &mut self.text {
            if !c.is_control() {
                let mut buf = [0u8; 4];
                t.insert(c.encode_utf8(&mut buf));
            }
        }
    }

    /// Finish the text being typed: an annotation when anything was typed (Esc, Enter, a
    /// click outside, another tool, an output).
    pub fn commit_text(&mut self) {
        let Some(edit) = self.text.take() else {
            return;
        };
        let typed = !edit.text.trim().is_empty();
        let after = edit.annotation();
        match edit.replacing {
            Some((index, old)) => {
                if typed {
                    let after = Annotation {
                        id: old.id,
                        kind: after.kind,
                    };
                    self.doc
                        .list
                        .insert(index.min(self.doc.list.len()), after.clone());
                    self.record_change(old, after);
                } else {
                    self.record_removal(vec![(index, old)]);
                }
            }
            None if typed => {
                self.add(after);
            }
            None => {}
        }
    }
}
