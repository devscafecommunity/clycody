//! A one-line question over the editor: a text to type or a yes/no.

use clycody_layout::{Key, Rect};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use clycody_db::{Table, Target};

use crate::db_ui::RowKey;
use crate::input::KeyInput;

/// Editable single line of text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineInput {
    text: String,
    /// Byte index of the cursor, on a char boundary.
    cursor: usize,
}

impl LineInput {
    /// Input holding `text`, with the cursor at byte `cursor` (clamped).
    pub fn new(text: impl Into<String>, cursor: usize) -> Self {
        let text = text.into();
        let mut cursor = cursor.min(text.len());
        while !text.is_char_boundary(cursor) {
            cursor -= 1;
        }
        Self { text, cursor }
    }

    /// Current text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Inserts `text` at the cursor, on one line.
    pub fn insert(&mut self, text: &str) {
        let text: String = text
            .trim_end_matches(['\r', '\n'])
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    fn before(&self) -> usize {
        self.text[..self.cursor]
            .chars()
            .next_back()
            .map_or(self.cursor, |c| self.cursor - c.len_utf8())
    }

    fn after(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }

    /// Start of the word (or path segment) before the cursor.
    fn word_start(&self) -> usize {
        let head = &self.text[..self.cursor];
        let trimmed = head.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed
            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
            .map_or(0, |i| {
                i + trimmed[i..].chars().next().map_or(0, char::len_utf8)
            })
    }

    /// Handles an editing key. Returns whether it was one.
    pub fn key(&mut self, key: KeyInput) -> bool {
        let word = key.chord.mods.ctrl || key.chord.mods.alt;
        match key.chord.key {
            Key::Left if word => self.cursor = self.word_start(),
            Key::Left => self.cursor = self.before(),
            Key::Right => self.cursor = self.after(),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.text.len(),
            Key::Delete => drop(self.text.drain(self.cursor..self.after())),
            Key::Backspace => {
                let from = if word {
                    self.word_start()
                } else {
                    self.before()
                };
                self.text.drain(from..self.cursor);
                self.cursor = from;
            }
            _ => match key.text {
                Some(c) => self.insert(c.encode_utf8(&mut [0; 4])),
                None => return false,
            },
        }
        true
    }

    /// Part of the text to show in `width` columns so that the cursor is
    /// visible, and the cursor's column in it.
    pub fn window(&self, width: usize) -> (&str, usize) {
        let mut start = 0;
        let mut col = self.text[..self.cursor].width();
        for (i, c) in self.text.char_indices() {
            if col < width.max(1) {
                break;
            }
            col -= c.width().unwrap_or(0);
            start = i + c.len_utf8();
        }
        (&self.text[start..], col)
    }
}

/// What an answered prompt does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// Create the file (or folder, ending in `/`) typed.
    Create {
        /// Always a folder.
        folder: bool,
    },
    /// Rename or move this path to the one typed.
    Rename(std::path::PathBuf),
    /// Move this path to the trash.
    Delete(std::path::PathBuf),
    /// Commit what is staged with the message typed.
    Commit,
    /// Add the server typed to the Tunnels tab.
    AddServer,
    /// Add the tunnel typed, through this server.
    AddTunnel(String),
    /// Add the database typed.
    AddDatabase,
    /// Connect with the password typed.
    DbPassword(Target),
    /// Run the SQL typed in this schema; `true`: the last one, now confirmed.
    DbQuery(Target, String, bool),
    /// Save the value typed in this column of a row.
    DbCell(Target, Box<(Table, RowKey, String)>),
    /// Empty this column of a row.
    DbNull(Target, Box<(Table, RowKey, String)>),
    /// Delete this row.
    DbDelete(Target, Box<(Table, RowKey)>),
    /// Remove these from Docker.
    DockerRemove(clycody_docker::Verb, Vec<String>),
}

/// An open prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// Effect of `Enter`.
    pub purpose: Purpose,
    /// Box title.
    pub title: String,
    /// Text being typed; `None` for a yes/no question.
    pub input: Option<LineInput>,
    /// Line below: a hint, or why the last answer was refused.
    pub note: String,
    /// `note` is an error.
    pub failed: bool,
    /// Box drawn this frame.
    pub rect: Rect,
}

impl Prompt {
    /// What is typed must not be seen.
    pub(crate) fn secret(&self) -> bool {
        matches!(self.purpose, Purpose::DbPassword(_))
    }

    /// Places the box in `area`.
    pub(crate) fn place(&mut self, area: Rect) {
        let w = area.w.saturating_sub(4).min(72);
        let h = if self.input.is_some() { 4 } else { 3 };
        self.rect = Rect::new(
            area.x + (area.w - w) / 2,
            area.y + 1.min(area.h),
            w,
            h.min(area.h.saturating_sub(1)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clycody_layout::Chord;

    fn press(i: &mut LineInput, keys: &[&str]) {
        for k in keys {
            let c = Chord::parse(k).unwrap();
            i.key(KeyInput::with(c.mods, c.key));
        }
    }

    #[test]
    fn editing() {
        let mut i = LineInput::new("src/é.rs", 6);
        press(&mut i, &["backspace", "x", "left", "y"]);
        assert_eq!(i.text(), "src/yx.rs");
        press(&mut i, &["home", "delete", "end", "!"]);
        assert_eq!(i.text(), "rc/yx.rs!");
        press(&mut i, &["ctrl+backspace"]);
        assert_eq!(i.text(), "rc/yx.");
        press(&mut i, &["ctrl+left", "ctrl+left", "z", "right"]);
        assert_eq!(i.text(), "zrc/yx.");
        press(
            &mut i,
            &["home", "left", "backspace", "end", "right", "delete"],
        );
        assert_eq!(i.text(), "zrc/yx.");
        i.insert("a\nb\r\n");
        assert_eq!(i.text(), "zrc/yx.a b");
        assert!(!i.key(KeyInput::plain(Key::F(5))));
    }

    #[test]
    fn long_text_scrolls_with_the_cursor() {
        let mut i = LineInput::new("abcdefgh", 8);
        assert_eq!(i.window(20), ("abcdefgh", 8));
        assert_eq!(i.window(4), ("fgh", 3));
        press(&mut i, &["home"]);
        assert_eq!(i.window(4), ("abcdefgh", 0));
        assert_eq!(LineInput::new("世界世界", 12).window(5), ("世界", 4));
        assert_eq!(LineInput::new("é", 1).window(5).1, 0, "clamped to a char");
    }
}
