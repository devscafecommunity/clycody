//! Per-tab editor view state, display-column math and editor key handling.

use clycody_config::EditorSettings;
use clycody_core::fold::FoldState;
use clycody_core::ops::{self, Change};
use clycody_core::{DocumentBuffer, Selection};
use clycody_layout::Key;
use unicode_width::UnicodeWidthChar;

use crate::input::KeyInput;

/// Editor settings that affect editing and display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorConfig {
    /// Display width of a tab character.
    pub tab_width: usize,
    /// Text inserted by Tab.
    pub indent: String,
    /// Lines kept visible above/below the cursor.
    pub scroll_off: usize,
    /// Lines scrolled per wheel notch.
    pub scroll_lines: usize,
    /// Open completion while typing.
    pub auto_complete: bool,
    /// Show the minimap.
    pub minimap: bool,
    /// Where fold regions come from.
    pub fold_mode: clycody_config::FoldMode,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self::from(&EditorSettings::default())
    }
}

impl From<&EditorSettings> for EditorConfig {
    fn from(s: &EditorSettings) -> Self {
        let indent = if s.insert_spaces {
            " ".repeat(s.tab_size)
        } else {
            "\t".into()
        };
        Self {
            tab_width: s.tab_size,
            indent,
            scroll_off: s.scroll_off,
            scroll_lines: s.scroll_lines,
            auto_complete: s.auto_complete,
            minimap: s.minimap,
            fold_mode: s.fold_mode,
        }
    }
}

/// View state of one tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct View {
    /// Cursor and selection.
    pub sel: Selection,
    /// First visible document line.
    pub scroll_line: usize,
    /// First visible display column.
    pub scroll_col: usize,
    /// Scroll to the cursor on the next frame.
    pub reveal: bool,
}

/// Display width of `c` at display column `col`.
pub fn char_width(c: char, col: usize, tab_width: usize) -> usize {
    match c {
        '\t' => tab_width.max(1) - col % tab_width.max(1),
        c => c.width().unwrap_or(0),
    }
}

/// Display column of char `col` in `line`.
pub fn display_col(line: &str, col: usize, tab_width: usize) -> usize {
    line.chars()
        .take(col)
        .fold(0, |d, c| d + char_width(c, d, tab_width))
}

/// Char column nearest to display column `dcol` in `line`.
pub fn col_at_display(line: &str, dcol: usize, tab_width: usize) -> usize {
    let mut d = 0;
    for (i, c) in line.chars().enumerate() {
        let w = char_width(c, d, tab_width);
        if dcol < d + w {
            // Clicking the right half of a wide cell lands after it.
            return if w > 1 && dcol - d >= w.div_ceil(2) {
                i + 1
            } else {
                i
            };
        }
        d += w;
    }
    line.chars().count()
}

/// Width of the line-number gutter for a document of `lines` lines.
pub fn gutter_width(lines: usize) -> u16 {
    // Digits, diagnostic dot, fold marker, space.
    (lines.max(1).ilog10() as u16 + 1).max(3) + 3
}

/// Adjusts the view's scroll so the cursor is visible in a `w`×`h` text area.
/// Rows are counted in visible lines, skipping those hidden by `folds`.
pub fn reveal(
    view: &mut View,
    buf: &DocumentBuffer,
    w: usize,
    h: usize,
    cfg: &EditorConfig,
    folds: &FoldState,
) {
    let (line, col) = buf.char_to_line_col(view.sel.head);
    let total = buf.len_lines();
    let off = cfg.scroll_off.min(h.saturating_sub(1) / 2);
    let top = folds.step(line, -(off as isize), total);
    if top < view.scroll_line {
        view.scroll_line = top;
    } else if h > 0 {
        // The highest top line that still shows `off` lines below the cursor.
        let lowest = folds.step(line, -((h - 1 - off) as isize), total);
        view.scroll_line = view.scroll_line.max(lowest);
    }
    let dcol = display_col(&buf.line_text(line), col, cfg.tab_width);
    if dcol < view.scroll_col {
        view.scroll_col = dcol.saturating_sub(4);
    } else if w > 0 && dcol >= view.scroll_col + w {
        view.scroll_col = dcol + 1 - w;
    }
}

/// Outcome of an editor key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorKey {
    /// Selection moved; no text change.
    Moved(Selection),
    /// Text change; `typing` asks for undo coalescing.
    Change {
        /// Edits and new selection.
        change: Change,
        /// Single typed char (merge into the previous undo group).
        typing: bool,
    },
    /// Not an editor key.
    Ignored,
}

/// Handles a navigation/editing key. `page` is the body height in lines.
pub fn handle_key(
    buf: &DocumentBuffer,
    sel: Selection,
    key: KeyInput,
    page: usize,
    cfg: &EditorConfig,
) -> EditorKey {
    let m = key.chord.mods;
    let ext = m.shift;
    if let Some(c) = key.text {
        let typing = sel.is_empty();
        return EditorKey::Change {
            change: ops::insert_text(sel, &c.to_string()),
            typing,
        };
    }
    let moved = |s: Selection| EditorKey::Moved(s);
    let change = |c: Option<Change>| {
        c.map_or(EditorKey::Moved(sel), |change| EditorKey::Change {
            change,
            typing: false,
        })
    };
    match key.chord.key {
        Key::Left if m.ctrl || m.alt => moved(sel.word_left(buf, ext)),
        Key::Right if m.ctrl || m.alt => moved(sel.word_right(buf, ext)),
        Key::Left => moved(sel.left(ext)),
        Key::Right => moved(sel.right(buf, ext)),
        Key::Up if !m.alt => moved(sel.vertical(buf, -1, ext)),
        Key::Down if !m.alt => moved(sel.vertical(buf, 1, ext)),
        Key::Home if m.ctrl => moved(sel.doc_start(ext)),
        Key::End if m.ctrl => moved(sel.doc_end(buf, ext)),
        Key::Home => moved(sel.line_start(buf, ext)),
        Key::End => moved(sel.line_end(buf, ext)),
        Key::PageUp if !m.ctrl => moved(sel.vertical(buf, -(page.max(1) as isize), ext)),
        Key::PageDown if !m.ctrl => moved(sel.vertical(buf, page.max(1) as isize, ext)),
        Key::Enter if !m.ctrl && !m.alt => change(Some(ops::newline(buf, sel))),
        Key::Tab if !m.ctrl && !m.alt => change(Some(ops::indent(sel, &cfg.indent))),
        Key::Backspace if m.ctrl || m.alt => change(ops::delete_word_back(buf, sel)),
        Key::Char('h') if m.ctrl && !m.alt => change(ops::delete_word_back(buf, sel)),
        Key::Backspace => change(ops::backspace(buf, sel, cfg.indent.chars().count())),
        Key::Delete => change(ops::delete_forward(buf, sel)),
        _ => EditorKey::Ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clycody_core::DocId;
    use clycody_layout::{Chord, Mods};

    fn buf(t: &str) -> DocumentBuffer {
        DocumentBuffer::from_text(DocId(1), t)
    }

    fn k(s: &str) -> KeyInput {
        let c = Chord::parse(s).unwrap();
        KeyInput::with(c.mods, c.key)
    }

    #[test]
    fn display_math() {
        assert_eq!(char_width('\t', 0, 4), 4);
        assert_eq!(char_width('\t', 3, 4), 1);
        assert_eq!(char_width('世', 0, 4), 2);
        assert_eq!(display_col("a\tb", 2, 4), 4);
        assert_eq!(display_col("世界", 1, 4), 2);
        assert_eq!(col_at_display("a\tb", 4, 4), 2);
        assert_eq!(col_at_display("a\tb", 1, 4), 1);
        assert_eq!(col_at_display("a\tb", 3, 4), 2);
        assert_eq!(col_at_display("abc", 99, 4), 3);
        assert_eq!(col_at_display("世界", 2, 4), 1);
        assert_eq!(gutter_width(5), 6);
        assert_eq!(gutter_width(12345), 8);
    }

    #[test]
    fn reveal_scrolls_both_axes() {
        let text: String = (0..100).map(|i| format!("{i}\n")).collect();
        let b = buf(&text);
        let cfg = EditorConfig::default();
        let mut v = View {
            sel: Selection::point(b.line_to_char(50)),
            ..Default::default()
        };
        reveal(&mut v, &b, 10, 20, &cfg, &FoldState::default());
        assert_eq!(v.scroll_line, 34);
        v.sel = Selection::point(0);
        reveal(&mut v, &b, 10, 20, &cfg, &FoldState::default());
        assert_eq!(v.scroll_line, 0);
        let wide = buf(&"x".repeat(50));
        let mut v = View {
            sel: Selection::point(40),
            ..Default::default()
        };
        reveal(&mut v, &wide, 10, 5, &cfg, &FoldState::default());
        assert_eq!(v.scroll_col, 31);
        v.sel = Selection::point(2);
        reveal(&mut v, &wide, 10, 5, &cfg, &FoldState::default());
        assert_eq!(v.scroll_col, 0);
    }

    #[test]
    fn keys_map_to_changes_and_moves() {
        let b = buf("foo bar\n  baz");
        let cfg = EditorConfig::default();
        let s = Selection::point(0);
        assert!(matches!(
            handle_key(&b, s, KeyInput::with(Mods::NONE, Key::Char('x')), 10, &cfg),
            EditorKey::Change { typing: true, .. }
        ));
        assert!(matches!(
            handle_key(&b, Selection::new(0, 2), k("x"), 10, &cfg),
            EditorKey::Change { typing: false, .. }
        ));
        assert_eq!(
            handle_key(&b, s, k("ctrl+right"), 10, &cfg),
            EditorKey::Moved(Selection::point(3))
        );
        assert_eq!(
            handle_key(&b, Selection::point(3), k("ctrl+left"), 10, &cfg),
            EditorKey::Moved(Selection::point(0))
        );
        assert_eq!(
            handle_key(&b, s, k("shift+right"), 10, &cfg),
            EditorKey::Moved(Selection::new(0, 1))
        );
        assert_eq!(
            handle_key(&b, Selection::point(1), k("left"), 10, &cfg),
            EditorKey::Moved(Selection::point(0))
        );
        assert_eq!(
            handle_key(&b, s, k("end"), 10, &cfg),
            EditorKey::Moved(Selection::point(7))
        );
        assert_eq!(
            handle_key(&b, Selection::point(12), k("home"), 10, &cfg),
            EditorKey::Moved(Selection::point(10))
        );
        assert_eq!(
            handle_key(&b, s, k("ctrl+end"), 10, &cfg),
            EditorKey::Moved(Selection::point(13))
        );
        assert_eq!(
            handle_key(&b, Selection::point(5), k("ctrl+home"), 10, &cfg),
            EditorKey::Moved(Selection::point(0))
        );
        let EditorKey::Moved(d) = handle_key(&b, s, k("down"), 10, &cfg) else {
            panic!()
        };
        assert_eq!(d.head, 8);
        let EditorKey::Moved(u) = handle_key(&b, d, k("up"), 10, &cfg) else {
            panic!()
        };
        assert_eq!(u.head, 0);
        let EditorKey::Moved(p) = handle_key(&b, s, k("pagedown"), 10, &cfg) else {
            panic!()
        };
        assert_eq!(
            p.head, 8,
            "page down clamps to the last line, keeping the column"
        );
        let EditorKey::Moved(p) = handle_key(&b, p, k("pageup"), 10, &cfg) else {
            panic!()
        };
        assert_eq!(p.head, 0);
        for key in [
            "enter",
            "tab",
            "backspace",
            "delete",
            "ctrl+backspace",
            "ctrl+h",
        ] {
            assert!(
                matches!(
                    handle_key(&b, Selection::point(5), k(key), 10, &cfg),
                    EditorKey::Change { .. }
                ),
                "{key}"
            );
        }
        assert_eq!(
            handle_key(&b, s, k("backspace"), 10, &cfg),
            EditorKey::Moved(s),
            "nothing to delete"
        );
        assert_eq!(handle_key(&b, s, k("f5"), 10, &cfg), EditorKey::Ignored);
    }
}
