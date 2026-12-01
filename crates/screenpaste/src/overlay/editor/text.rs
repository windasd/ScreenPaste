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
const NEWLINE: char = '\n';

/// Text being typed, committed as a text annotation when done.
pub(in crate::overlay) struct TextEdit {
    pub origin: Point,
    pub text: String,
    /// The caret, as a char index into `text`.
    pub caret: usize,
    pub style: TextStyle,
    /// The annotation being typed again (double-click), with its index, put back on commit.
    pub replacing: Option<(usize, Annotation)>,
    /// The box's own undo (Ctrl+Z while typing): the text and caret before each edit, a run
    /// of typed characters being one step.
    undo: Vec<(String, usize)>,
    typing_run: bool,
}

impl TextEdit {
    pub fn new(
        origin: Point,
        text: String,
        style: TextStyle,
        replacing: Option<(usize, Annotation)>,
    ) -> TextEdit {
        TextEdit {
            origin,
            caret: text.chars().count(),
            text,
            style,
            replacing,
            undo: Vec::new(),
            typing_run: false,
        }
    }

    /// Remember the text before an edit; consecutive typed characters share one step.
    fn snapshot(&mut self, typing: bool) {
        if !(typing && self.typing_run) {
            self.undo.push((self.text.clone(), self.caret));
        }
        self.typing_run = typing;
    }

    /// Ctrl+Z in the box: take back the last edit. False when there is nothing left to take
    /// back, so the overlay's undo runs instead.
    pub fn undo_typing(&mut self) -> bool {
        let Some((text, caret)) = self.undo.pop() else {
            return false;
        };
        self.text = text;
        self.caret = caret;
        self.typing_run = false;
        true
    }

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
        if clean.is_empty() {
            return;
        }
        let mut chars = clean.chars();
        let typing = matches!((chars.next(), chars.next()), (Some(c), None) if c != NEWLINE);
        self.snapshot(typing);
        self.text.insert_str(at, &clean);
        self.caret += clean.chars().count();
    }

    /// A key the box handles itself; false leaves it to the overlay.
    pub fn key(&mut self, key: Key, shift: bool) -> bool {
        match key {
            Key::Back => {
                if self.caret > 0 {
                    self.snapshot(false);
                    let at = self.byte_at(self.caret - 1);
                    self.text.remove(at);
                    self.caret -= 1;
                }
            }
            Key::Delete => {
                if self.caret < self.char_count() {
                    self.snapshot(false);
                    let at = self.byte_at(self.caret);
                    self.text.remove(at);
                }
            }
            Key::Left | Key::Right | Key::Home | Key::End => {
                self.typing_run = false;
                self.caret = match key {
                    Key::Left => self.caret.saturating_sub(1),
                    Key::Right => (self.caret + 1).min(self.char_count()),
                    Key::Home => self.line_start(),
                    _ => self.line_end(),
                };
            }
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
        self.text = Some(TextEdit::new(
            at,
            String::new(),
            self.tool_text_style(),
            None,
        ));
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
        self.text = Some(TextEdit::new(
            *origin,
            text.clone(),
            style.clone(),
            Some((index, old.clone())),
        ));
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
