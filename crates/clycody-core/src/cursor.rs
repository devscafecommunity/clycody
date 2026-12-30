//! Selections and cursor motions over a [`DocumentBuffer`].
//!
//! A [`Selection`] is an `anchor`/`head` pair of char indices; the head is the
//! visible cursor. Motions take `extend`: when true the anchor stays put
//! (Shift+motion), otherwise the selection collapses onto the new head.

use crate::buffer::DocumentBuffer;
use crate::edit::CharRange;

/// Cursor plus optional selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    /// Fixed end of the selection.
    pub anchor: usize,
    /// Moving end (the caret).
    pub head: usize,
    /// Column remembered across vertical moves.
    pub goal_col: Option<usize>,
}

/// Char classes used by word motions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

impl Selection {
    /// Collapsed selection at `pos`.
    pub fn point(pos: usize) -> Self {
        Self {
            anchor: pos,
            head: pos,
            goal_col: None,
        }
    }

    /// Selection from `anchor` to `head`.
    pub fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            goal_col: None,
        }
    }

    /// Selected range (ordered).
    pub fn range(&self) -> CharRange {
        CharRange::new(self.anchor, self.head)
    }

    /// True when nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Clamps both ends to the document length.
    pub fn clamp(self, buf: &DocumentBuffer) -> Self {
        let n = buf.len_chars();
        Self {
            anchor: self.anchor.min(n),
            head: self.head.min(n),
            goal_col: self.goal_col,
        }
    }

    fn to(self, head: usize, extend: bool) -> Self {
        let anchor = if extend { self.anchor } else { head };
        Self {
            anchor,
            head,
            goal_col: None,
        }
    }

    /// One char left; collapses to the selection start when not extending.
    pub fn left(self, extend: bool) -> Self {
        if !extend && !self.is_empty() {
            return Self::point(self.range().start);
        }
        self.to(self.head.saturating_sub(1), extend)
    }

    /// One char right; collapses to the selection end when not extending.
    pub fn right(self, buf: &DocumentBuffer, extend: bool) -> Self {
        if !extend && !self.is_empty() {
            return Self::point(self.range().end);
        }
        self.to((self.head + 1).min(buf.len_chars()), extend)
    }

    /// Moves `delta` lines (negative = up), keeping the goal column.
    pub fn vertical(self, buf: &DocumentBuffer, delta: isize, extend: bool) -> Self {
        let (line, col) = buf.char_to_line_col(self.head);
        let goal = self.goal_col.unwrap_or(col);
        let last = buf.len_lines() - 1;
        let target = line.saturating_add_signed(delta).min(last);
        let head = if delta < 0 && line == 0 {
            0
        } else if delta > 0 && line == last {
            buf.len_chars()
        } else {
            buf.line_col_to_char(target, goal)
        };
        let mut s = self.to(head, extend);
        s.goal_col = Some(goal);
        s
    }

    /// Smart home: first non-blank char, or column 0 if already there.
    pub fn line_start(self, buf: &DocumentBuffer, extend: bool) -> Self {
        let (line, col) = buf.char_to_line_col(self.head);
        let text = buf.line_text(line);
        let indent = text.chars().take_while(|c| c.is_whitespace()).count();
        let target = if col == indent { 0 } else { indent };
        self.to(buf.line_to_char(line) + target, extend)
    }

    /// End of the current line.
    pub fn line_end(self, buf: &DocumentBuffer, extend: bool) -> Self {
        let line = buf.char_to_line(self.head);
        self.to(buf.line_to_char(line) + buf.line_len(line), extend)
    }

    /// Start of the previous word.
    pub fn word_left(self, buf: &DocumentBuffer, extend: bool) -> Self {
        let mut pos = self.head;
        while pos > 0
            && buf
                .char_at(pos - 1)
                .is_some_and(|c| class(c) == Class::Space)
        {
            pos -= 1;
        }
        if let Some(cls) = pos.checked_sub(1).and_then(|p| buf.char_at(p)).map(class) {
            while pos > 0 && buf.char_at(pos - 1).is_some_and(|c| class(c) == cls) {
                pos -= 1;
            }
        }
        self.to(pos, extend)
    }

    /// End of the next word.
    pub fn word_right(self, buf: &DocumentBuffer, extend: bool) -> Self {
        let n = buf.len_chars();
        let mut pos = self.head;
        while pos < n && buf.char_at(pos).is_some_and(|c| class(c) == Class::Space) {
            pos += 1;
        }
        if let Some(cls) = buf.char_at(pos).map(class) {
            while pos < n && buf.char_at(pos).is_some_and(|c| class(c) == cls) {
                pos += 1;
            }
        }
        self.to(pos, extend)
    }

    /// Start of the document.
    pub fn doc_start(self, extend: bool) -> Self {
        self.to(0, extend)
    }

    /// End of the document.
    pub fn doc_end(self, buf: &DocumentBuffer, extend: bool) -> Self {
        self.to(buf.len_chars(), extend)
    }

    /// Selects the whole document.
    pub fn all(buf: &DocumentBuffer) -> Self {
        Self::new(0, buf.len_chars())
    }

    /// Selects the word under `pos` (double click).
    pub fn word_at(buf: &DocumentBuffer, pos: usize) -> Self {
        let n = buf.len_chars();
        let probe = if pos < n { pos } else { pos.saturating_sub(1) };
        let Some(cls) = buf.char_at(probe).map(class) else {
            return Self::point(pos);
        };
        let mut start = probe;
        while start > 0 && buf.char_at(start - 1).is_some_and(|c| class(c) == cls) {
            start -= 1;
        }
        let mut end = probe;
        while end < n && buf.char_at(end).is_some_and(|c| class(c) == cls) {
            end += 1;
        }
        Self::new(start, end)
    }

    /// Selects the whole line of `pos`, including its newline (triple click).
    pub fn line_at(buf: &DocumentBuffer, pos: usize) -> Self {
        let line = buf.char_to_line(pos);
        let start = buf.line_to_char(line);
        let end = if line + 1 < buf.len_lines() {
            buf.line_to_char(line + 1)
        } else {
            buf.len_chars()
        };
        Self::new(start, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::DocId;

    fn b(t: &str) -> DocumentBuffer {
        DocumentBuffer::from_text(DocId(1), t)
    }

    #[test]
    fn horizontal_and_collapse() {
        let buf = b("abc");
        let s = Selection::point(1).right(&buf, true).right(&buf, true);
        assert_eq!(s.range(), CharRange::new(1, 3));
        assert_eq!(s.right(&buf, true).head, 3, "clamped at end");
        assert_eq!(s.left(false), Selection::point(1));
        assert_eq!(s.right(&buf, false), Selection::point(3));
        assert_eq!(Selection::point(0).left(false).head, 0);
        assert_eq!(Selection::point(2).left(true).range(), CharRange::new(1, 2));
    }

    #[test]
    fn vertical_keeps_goal_column() {
        let buf = b("long line\nab\nanother");
        let s = Selection::point(7).vertical(&buf, 1, false);
        assert_eq!(buf.char_to_line_col(s.head), (1, 2));
        let s = s.vertical(&buf, 1, false);
        assert_eq!(buf.char_to_line_col(s.head), (2, 7));
        let up = Selection::point(3).vertical(&buf, -1, false);
        assert_eq!(up.head, 0, "up on first line goes to start");
        let down = s.vertical(&buf, 1, false);
        assert_eq!(down.head, buf.len_chars(), "down on last line goes to end");
    }

    #[test]
    fn smart_home_and_end() {
        let buf = b("    code();\nx");
        let s = Selection::point(8).line_start(&buf, false);
        assert_eq!(s.head, 4);
        assert_eq!(s.line_start(&buf, false).head, 0);
        assert_eq!(Selection::point(0).line_start(&buf, false).head, 4);
        assert_eq!(
            Selection::point(2).line_end(&buf, true).range(),
            CharRange::new(2, 11)
        );
    }

    #[test]
    fn word_motions() {
        let buf = b("let foo_bar = x.y;");
        let s = Selection::point(0).word_right(&buf, false);
        assert_eq!(s.head, 3);
        let s = s.word_right(&buf, false);
        assert_eq!(s.head, 11);
        let s = s.word_right(&buf, false);
        assert_eq!(s.head, 13, "punctuation is its own word");
        assert_eq!(Selection::point(11).word_left(&buf, false).head, 4);
        assert_eq!(Selection::point(4).word_left(&buf, false).head, 0);
        assert_eq!(Selection::point(0).word_left(&buf, false).head, 0);
        let end = buf.len_chars();
        assert_eq!(Selection::point(end).word_right(&buf, false).head, end);
    }

    #[test]
    fn doc_bounds_word_line_and_all() {
        let buf = b("ab cd\nef");
        assert_eq!(Selection::point(4).doc_start(false).head, 0);
        assert_eq!(Selection::point(0).doc_end(&buf, false).head, 8);
        assert_eq!(Selection::all(&buf).range(), CharRange::new(0, 8));
        assert_eq!(Selection::word_at(&buf, 4).range(), CharRange::new(3, 5));
        assert_eq!(Selection::word_at(&buf, 8).range(), CharRange::new(6, 8));
        assert_eq!(Selection::word_at(&b(""), 0), Selection::point(0));
        assert_eq!(Selection::line_at(&buf, 1).range(), CharRange::new(0, 6));
        assert_eq!(Selection::line_at(&buf, 7).range(), CharRange::new(6, 8));
        assert_eq!(
            Selection::new(9, 20).clamp(&buf).range(),
            CharRange::new(8, 8)
        );
    }
}
