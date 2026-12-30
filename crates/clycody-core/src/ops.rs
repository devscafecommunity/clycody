//! Editing operations: turn a selection + intent into edits and a new selection.
//!
//! Functions return `None` when there is nothing to do. The caller applies the
//! edits to the buffer (so undo grouping and versioning stay in one place).

use crate::buffer::DocumentBuffer;
use crate::cursor::Selection;
use crate::edit::{CharRange, Edit};

/// Result of an editing operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Edits to apply, in order.
    pub edits: Vec<Edit>,
    /// Selection after the edits.
    pub selection: Selection,
}

/// Replaces the selection with `text`; cursor lands after it.
pub fn insert_text(sel: Selection, text: &str) -> Change {
    let range = sel.range();
    let at = range.start + text.replace("\r\n", "\n").chars().count();
    Change {
        edits: vec![Edit::replace(range, text)],
        selection: Selection::point(at),
    }
}

/// Newline that keeps the current line's leading whitespace.
pub fn newline(buf: &DocumentBuffer, sel: Selection) -> Change {
    let start = sel.range().start;
    let (line, col) = buf.char_to_line_col(start);
    let indent: String = buf
        .line_text(line)
        .chars()
        .take(col)
        .take_while(|c| c.is_whitespace())
        .collect();
    insert_text(sel, &format!("\n{indent}"))
}

/// Deletes the selection, or the char before the cursor. In leading
/// whitespace made of spaces, deletes back to the previous `indent_width` stop.
pub fn backspace(buf: &DocumentBuffer, sel: Selection, indent_width: usize) -> Option<Change> {
    if !sel.is_empty() {
        return Some(delete_range(sel.range()));
    }
    let pos = sel.head;
    if pos == 0 {
        return None;
    }
    let (line, col) = buf.char_to_line_col(pos);
    let before: String = buf.line_text(line).chars().take(col).collect();
    let width = indent_width.max(1);
    let n = if col > 0 && before.chars().all(|c| c == ' ') {
        let rem = col % width;
        if rem == 0 { width.min(col) } else { rem }
    } else {
        1
    };
    Some(delete_range(CharRange::new(pos - n, pos)))
}

/// Deletes the selection, or the char after the cursor.
pub fn delete_forward(buf: &DocumentBuffer, sel: Selection) -> Option<Change> {
    if !sel.is_empty() {
        return Some(delete_range(sel.range()));
    }
    (sel.head < buf.len_chars()).then(|| delete_range(CharRange::new(sel.head, sel.head + 1)))
}

/// Deletes the selection, or back to the previous word start.
pub fn delete_word_back(buf: &DocumentBuffer, sel: Selection) -> Option<Change> {
    if !sel.is_empty() {
        return Some(delete_range(sel.range()));
    }
    let to = sel.word_left(buf, false).head;
    (to < sel.head).then(|| delete_range(CharRange::new(to, sel.head)))
}

/// Inserts one indent unit at the cursor (or replaces the selection).
pub fn indent(sel: Selection, unit: &str) -> Change {
    insert_text(sel, unit)
}

/// Deletes the current line (or every line touched by the selection).
pub fn delete_lines(buf: &DocumentBuffer, sel: Selection) -> Change {
    let r = sel.range();
    let first = buf.char_to_line(r.start);
    let last = buf.char_to_line(r.end);
    let start = buf.line_to_char(first);
    let (start, end) = if last + 1 < buf.len_lines() {
        (start, buf.line_to_char(last + 1))
    } else if first > 0 {
        // Last line: also eat the newline before it.
        (start - 1, buf.len_chars())
    } else {
        (start, buf.len_chars())
    };
    Change {
        edits: vec![Edit::delete(CharRange::new(start, end))],
        selection: Selection::point(start),
    }
}

fn delete_range(range: CharRange) -> Change {
    Change {
        edits: vec![Edit::delete(range)],
        selection: Selection::point(range.start),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::DocId;
    use crate::edit::EditSource;

    fn run(text: &str, change: Option<Change>) -> (String, usize) {
        let mut buf = DocumentBuffer::from_text(DocId(1), text);
        let c = change.expect("change");
        buf.apply(EditSource::User, c.edits).unwrap();
        (buf.text(), c.selection.head)
    }

    fn b(t: &str) -> DocumentBuffer {
        DocumentBuffer::from_text(DocId(1), t)
    }

    #[test]
    fn insert_replaces_selection() {
        assert_eq!(
            run("hello", Some(insert_text(Selection::new(1, 4), "EY"))),
            ("hEYo".into(), 3)
        );
        assert_eq!(
            run("", Some(insert_text(Selection::point(0), "a\r\nb"))),
            ("a\nb".into(), 3)
        );
    }

    #[test]
    fn newline_keeps_indent() {
        let t = "    fn x() {";
        assert_eq!(
            run(t, Some(newline(&b(t), Selection::point(12)))),
            ("    fn x() {\n    ".into(), 17)
        );
        assert_eq!(
            run("  ab", Some(newline(&b("  ab"), Selection::point(1)))),
            (" \n  ab".into(), 3)
        );
    }

    #[test]
    fn backspace_variants() {
        assert!(backspace(&b("x"), Selection::point(0), 4).is_none());
        assert_eq!(
            run("abc", backspace(&b("abc"), Selection::point(2), 4)),
            ("ac".into(), 1)
        );
        assert_eq!(
            run("abc", backspace(&b("abc"), Selection::new(0, 2), 4)),
            ("c".into(), 0)
        );
        let t = "        x";
        assert_eq!(
            run(t, backspace(&b(t), Selection::point(8), 4)),
            ("    x".into(), 4)
        );
        let t = "      x";
        assert_eq!(
            run(t, backspace(&b(t), Selection::point(6), 4)),
            ("    x".into(), 4)
        );
        let t = "a\nb";
        assert_eq!(
            run(t, backspace(&b(t), Selection::point(2), 4)),
            ("ab".into(), 1)
        );
    }

    #[test]
    fn delete_forward_and_word_back() {
        assert!(delete_forward(&b("a"), Selection::point(1)).is_none());
        assert_eq!(
            run("ab", delete_forward(&b("ab"), Selection::point(0))),
            ("b".into(), 0)
        );
        assert_eq!(
            run("ab", delete_forward(&b("ab"), Selection::new(0, 2))),
            ("".into(), 0)
        );
        let t = "foo bar";
        assert_eq!(
            run(t, delete_word_back(&b(t), Selection::point(7))),
            ("foo ".into(), 4)
        );
        assert!(delete_word_back(&b(t), Selection::point(0)).is_none());
        assert_eq!(
            run(t, delete_word_back(&b(t), Selection::new(1, 3))),
            ("f bar".into(), 1)
        );
    }

    #[test]
    fn indent_and_delete_lines() {
        assert_eq!(
            run("x", Some(indent(Selection::point(0), "    "))),
            ("    x".into(), 4)
        );
        let t = "a\nb\nc";
        assert_eq!(
            run(t, Some(delete_lines(&b(t), Selection::point(2)))),
            ("a\nc".into(), 2)
        );
        assert_eq!(
            run(t, Some(delete_lines(&b(t), Selection::point(4)))),
            ("a\nb".into(), 3)
        );
        assert_eq!(
            run("solo", Some(delete_lines(&b("solo"), Selection::point(1)))),
            ("".into(), 0)
        );
        assert_eq!(
            run(t, Some(delete_lines(&b(t), Selection::new(0, 3)))),
            ("c".into(), 0)
        );
    }
}
