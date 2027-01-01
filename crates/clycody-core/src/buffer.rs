//! Document buffers (`DocId`, `DocVersion`, rope-backed text, undo/redo, save).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::edit::{AppliedEdit, CharRange, Edit, EditSource, GroupId, UndoGroup};

/// Stable identifier of an open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocId(pub u64);

/// Monotonic document revision. Bumped by every apply, undo and redo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct DocVersion(pub u64);

impl DocVersion {
    /// The following version.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Line terminator used on disk. Text is always `\n` in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// `\n`
    #[default]
    Lf,
    /// `\r\n`
    Crlf,
}

/// Errors from buffer operations.
#[derive(Debug, thiserror::Error)]
pub enum BufferError {
    /// An edit referenced chars beyond the end of the document.
    #[error("edit range {start}..{end} out of bounds (document has {len} chars)")]
    OutOfBounds {
        /// Range start.
        start: usize,
        /// Range end.
        end: usize,
        /// Document length in chars.
        len: usize,
    },
    /// Save requested on a buffer without a path.
    #[error("buffer has no path")]
    NoPath,
    /// Filesystem failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Where undo/redo left the document, so callers can place the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Restore {
    /// New document version.
    pub version: DocVersion,
    /// Suggested cursor position (char index).
    pub cursor: usize,
}

/// A text document: rope, path, version and undo history.
#[derive(Debug, Clone)]
pub struct DocumentBuffer {
    id: DocId,
    path: Option<PathBuf>,
    version: DocVersion,
    rope: Rope,
    line_ending: LineEnding,
    undo: Vec<UndoGroup>,
    redo: Vec<UndoGroup>,
    /// Undo-stack depth matching the file on disk; `None` if unreachable.
    clean_depth: Option<usize>,
    next_group: GroupId,
    /// The file when it was last read or written; `None` if there was none.
    stamp: Option<Stamp>,
}

/// Tells whether a file changed: time and size.
type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl DocumentBuffer {
    /// Empty, pathless, clean buffer.
    pub fn new(id: DocId) -> Self {
        Self::from_text(id, "")
    }

    /// Clean buffer holding `text` (CRLF is normalized to LF).
    pub fn from_text(id: DocId, text: &str) -> Self {
        let line_ending = detect_line_ending(text);
        let normalized = text.replace("\r\n", "\n");
        Self {
            id,
            path: None,
            version: DocVersion::default(),
            rope: Rope::from_str(&normalized),
            line_ending,
            undo: Vec::new(),
            redo: Vec::new(),
            clean_depth: Some(0),
            next_group: 1,
            stamp: None,
        }
    }

    /// Loads `path`. A missing file yields an empty buffer bound to that path.
    pub fn open(id: DocId, path: impl Into<PathBuf>) -> Result<Self, BufferError> {
        let path = path.into();
        // Before reading: a change in between is noticed later.
        let stamp = stamp(&path);
        let text = match fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let mut buf = Self::from_text(id, &text);
        buf.path = Some(path);
        buf.stamp = stamp;
        Ok(buf)
    }

    /// Document id.
    pub fn id(&self) -> DocId {
        self.id
    }

    /// File path, if any.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Rebinds the buffer to another path (does not write).
    pub fn set_path(&mut self, path: impl Into<PathBuf>) {
        self.path = Some(path.into());
    }

    /// Current version.
    pub fn version(&self) -> DocVersion {
        self.version
    }

    /// On-disk line terminator.
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// True when the text differs from the last save/load.
    pub fn is_dirty(&self) -> bool {
        self.clean_depth != Some(self.undo.len())
    }

    /// Underlying rope (read-only).
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Whole text as a `String` (LF line endings).
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Length in chars.
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// Number of lines (an empty document has one line).
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// Char index where `line` starts (clamped to the last line).
    pub fn line_to_char(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.len_lines() - 1))
    }

    /// Line containing char index `pos` (clamped).
    pub fn char_to_line(&self, pos: usize) -> usize {
        self.rope.char_to_line(pos.min(self.len_chars()))
    }

    /// Length of `line` in chars, excluding the newline.
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }
        let slice = self.rope.line(line);
        let n = slice.len_chars();
        if n > 0 && slice.char(n - 1) == '\n' {
            n - 1
        } else {
            n
        }
    }

    /// Text of `line` without its newline (empty if out of range).
    pub fn line_text(&self, line: usize) -> String {
        if line >= self.len_lines() {
            return String::new();
        }
        let mut s = self.rope.line(line).to_string();
        if s.ends_with('\n') {
            s.pop();
        }
        s
    }

    /// Char at `pos`, if any.
    pub fn char_at(&self, pos: usize) -> Option<char> {
        (pos < self.len_chars()).then(|| self.rope.char(pos))
    }

    /// `(line, col)` of char index `pos` (clamped).
    pub fn char_to_line_col(&self, pos: usize) -> (usize, usize) {
        let pos = pos.min(self.len_chars());
        let line = self.rope.char_to_line(pos);
        (line, pos - self.rope.line_to_char(line))
    }

    /// Char index of `(line, col)`, clamping both to the document.
    pub fn line_col_to_char(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.len_lines() - 1);
        self.rope.line_to_char(line) + col.min(self.line_len(line))
    }

    /// Text in `range` (clamped).
    pub fn slice(&self, range: CharRange) -> String {
        let end = range.end.min(self.len_chars());
        let start = range.start.min(end);
        self.rope.slice(start..end).to_string()
    }

    /// Applies `edits` in order as one undo group. Each edit is relative to the
    /// text left by the previous one. On error nothing is changed.
    pub fn apply(
        &mut self,
        source: EditSource,
        edits: Vec<Edit>,
    ) -> Result<DocVersion, BufferError> {
        self.apply_inner(source, edits, false)
    }

    /// Like [`apply`](Self::apply) but merges consecutive typing into the
    /// previous group (breaking at word starts), so undo removes words, not chars.
    pub fn apply_typing(
        &mut self,
        source: EditSource,
        edits: Vec<Edit>,
    ) -> Result<DocVersion, BufferError> {
        self.apply_inner(source, edits, true)
    }

    fn apply_inner(
        &mut self,
        source: EditSource,
        edits: Vec<Edit>,
        coalesce: bool,
    ) -> Result<DocVersion, BufferError> {
        if edits.is_empty() {
            return Ok(self.version);
        }
        let mut applied = Vec::with_capacity(edits.len());
        for edit in &edits {
            match self.raw_apply(edit.range, &edit.text) {
                Ok(a) => applied.push(a),
                Err(e) => {
                    for a in applied.iter().rev() {
                        self.raw_invert(a);
                    }
                    return Err(e);
                }
            }
        }
        let base_version = self.version;
        self.version = self.version.next();
        // A saved state sitting in the redo stack becomes unreachable.
        if matches!(self.clean_depth, Some(d) if d > self.undo.len()) {
            self.clean_depth = None;
        }
        self.redo.clear();

        let typing = coalesce && applied.len() == 1 && is_typing(&applied[0]);
        if typing && self.can_merge(source, &applied[0]) {
            let group = self.undo.last_mut().expect("can_merge checked");
            group.edits.extend(applied);
            group.after_version = self.version;
            return Ok(self.version);
        }
        let id = self.next_group;
        self.next_group += 1;
        self.undo.push(UndoGroup {
            id,
            source,
            base_version,
            after_version: self.version,
            edits: applied,
            coalescable: typing,
        });
        Ok(self.version)
    }

    fn can_merge(&self, source: EditSource, new: &AppliedEdit) -> bool {
        let Some(group) = self.undo.last() else {
            return false;
        };
        if !group.coalescable || group.source != source || self.clean_depth == Some(self.undo.len())
        {
            return false;
        }
        let Some(prev) = group.edits.last() else {
            return false;
        };
        if prev.start + prev.inserted_len() != new.start {
            return false;
        }
        let prev_ws = prev
            .inserted
            .chars()
            .last()
            .is_some_and(char::is_whitespace);
        let new_ws = new.inserted.chars().next().is_some_and(char::is_whitespace);
        !(prev_ws && !new_ws)
    }

    /// Undoes the last group.
    pub fn undo(&mut self) -> Option<Restore> {
        let mut group = self.undo.pop()?;
        for a in group.edits.iter().rev() {
            self.raw_invert(a);
        }
        let first = group.edits.first().expect("groups are never empty");
        let cursor = first.start + first.removed_len();
        self.version = self.version.next();
        group.coalescable = false;
        self.redo.push(group);
        Some(Restore {
            version: self.version,
            cursor,
        })
    }

    /// Redoes the last undone group.
    pub fn redo(&mut self) -> Option<Restore> {
        let mut group = self.redo.pop()?;
        for a in &group.edits {
            let end = a.start + a.removed_len();
            self.rope.remove(a.start..end);
            self.rope.insert(a.start, &a.inserted);
        }
        let last = group.edits.last().expect("groups are never empty");
        let cursor = last.start + last.inserted_len();
        self.version = self.version.next();
        group.after_version = self.version;
        self.undo.push(group);
        Some(Restore {
            version: self.version,
            cursor,
        })
    }

    /// Number of undoable groups.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Writes to the bound path atomically (temp file + rename) and marks clean.
    pub fn save(&mut self) -> Result<(), BufferError> {
        let path = self.path.clone().ok_or(BufferError::NoPath)?;
        let mut text = self.rope.to_string();
        if self.line_ending == LineEnding::Crlf {
            text = text.replace('\n', "\r\n");
        }
        write_atomic(&path, text.as_bytes())?;
        self.clean_depth = Some(self.undo.len());
        self.stamp = stamp(&path);
        Ok(())
    }

    /// Something else wrote, made or removed the file since it was last read
    /// or saved here.
    pub fn changed_on_disk(&self) -> bool {
        self.path.as_deref().is_some_and(|p| stamp(p) != self.stamp)
    }

    /// The text is now what `disk`, just read from the same file, holds: not
    /// dirty, with its line endings. The history stays.
    pub fn mark_read(&mut self, disk: &Self) {
        debug_assert_eq!(self.rope, disk.rope);
        self.line_ending = disk.line_ending;
        self.stamp = disk.stamp;
        self.clean_depth = Some(self.undo.len());
    }

    /// Rebinds to `path` and saves.
    pub fn save_as(&mut self, path: impl Into<PathBuf>) -> Result<(), BufferError> {
        self.path = Some(path.into());
        self.save()
    }

    fn raw_apply(&mut self, range: CharRange, text: &str) -> Result<AppliedEdit, BufferError> {
        let len = self.rope.len_chars();
        if range.start > range.end || range.end > len {
            return Err(BufferError::OutOfBounds {
                start: range.start,
                end: range.end,
                len,
            });
        }
        let removed = self.rope.slice(range.start..range.end).to_string();
        self.rope.remove(range.start..range.end);
        let inserted = text.replace("\r\n", "\n");
        self.rope.insert(range.start, &inserted);
        Ok(AppliedEdit {
            start: range.start,
            removed,
            inserted,
        })
    }

    fn raw_invert(&mut self, a: &AppliedEdit) {
        let end = a.start + a.inserted_len();
        self.rope.remove(a.start..end);
        self.rope.insert(a.start, &a.removed);
    }
}

fn is_typing(a: &AppliedEdit) -> bool {
    let mut chars = a.inserted.chars();
    a.removed.is_empty() && matches!((chars.next(), chars.next()), (Some(c), None) if c != '\n')
}

fn detect_line_ending(text: &str) -> LineEnding {
    match text.find('\n') {
        Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => LineEnding::Crlf,
        _ => LineEnding::Lf,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.clycody-tmp-{}", std::process::id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(text: &str) -> DocumentBuffer {
        DocumentBuffer::from_text(DocId(1), text)
    }

    #[test]
    fn line_queries() {
        let b = buf("ab\ncde\n");
        assert_eq!(b.len_lines(), 3);
        assert_eq!(b.line_text(1), "cde");
        assert_eq!(b.line_len(1), 3);
        assert_eq!(b.line_len(2), 0);
        assert_eq!(b.line_len(9), 0);
        assert_eq!(b.line_text(9), "");
        assert_eq!(b.char_to_line_col(4), (1, 1));
        assert_eq!(b.line_col_to_char(1, 99), 6);
        assert_eq!(b.line_col_to_char(99, 0), 7);
        assert_eq!(b.char_at(0), Some('a'));
        assert_eq!(b.char_at(99), None);
        assert_eq!(b.slice(CharRange::new(1, 4)), "b\nc");
        assert_eq!(b.line_to_char(1), 3);
        assert_eq!(b.char_to_line(99), 2);
    }

    #[test]
    fn apply_bumps_version_and_dirty() {
        let mut b = buf("hello");
        assert!(!b.is_dirty());
        let v = b
            .apply(EditSource::User, vec![Edit::insert(5, " world")])
            .unwrap();
        assert_eq!(v, DocVersion(1));
        assert_eq!(b.text(), "hello world");
        assert!(b.is_dirty());
    }

    #[test]
    fn empty_apply_is_noop() {
        let mut b = buf("x");
        assert_eq!(b.apply(EditSource::User, vec![]).unwrap(), DocVersion(0));
        assert_eq!(b.undo_depth(), 0);
    }

    #[test]
    fn failed_group_rolls_back() {
        let mut b = buf("abc");
        let err = b
            .apply(
                EditSource::User,
                vec![Edit::insert(0, "X"), Edit::delete(CharRange::new(2, 50))],
            )
            .unwrap_err();
        assert!(matches!(err, BufferError::OutOfBounds { len: 4, .. }));
        assert_eq!(b.text(), "abc");
        assert_eq!(b.version(), DocVersion(0));
        assert!(!b.is_dirty());
    }

    #[test]
    fn undo_redo_group_and_versions_stay_monotonic() {
        let mut b = buf("abc");
        b.apply(
            EditSource::AgentJob(7),
            vec![
                Edit::replace(CharRange::new(0, 1), "XY"),
                Edit::insert(4, "!"),
            ],
        )
        .unwrap();
        assert_eq!(b.text(), "XYbc!");
        let r = b.undo().unwrap();
        assert_eq!(b.text(), "abc");
        assert_eq!(r.version, DocVersion(2));
        assert_eq!(r.cursor, 1);
        assert!(!b.is_dirty());
        let r = b.redo().unwrap();
        assert_eq!(b.text(), "XYbc!");
        assert_eq!(r.version, DocVersion(3));
        assert_eq!(r.cursor, 5);
        assert!(b.undo().is_some());
        assert!(b.undo().is_none());
        assert!(b.redo().is_some());
        assert!(b.redo().is_none());
    }

    #[test]
    fn typing_coalesces_by_word() {
        let mut b = buf("");
        for (i, c) in "foo bar".chars().enumerate() {
            b.apply_typing(EditSource::User, vec![Edit::insert(i, c.to_string())])
                .unwrap();
        }
        assert_eq!(b.text(), "foo bar");
        assert_eq!(b.undo_depth(), 2);
        b.undo();
        assert_eq!(b.text(), "foo ");
        b.undo();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn typing_does_not_merge_across_gaps_newlines_or_saves() {
        let mut b = buf("");
        b.apply_typing(EditSource::User, vec![Edit::insert(0, "a")])
            .unwrap();
        b.apply_typing(EditSource::User, vec![Edit::insert(0, "b")])
            .unwrap(); // not adjacent
        assert_eq!(b.undo_depth(), 2);
        b.apply_typing(EditSource::User, vec![Edit::insert(2, "\n")])
            .unwrap();
        b.apply_typing(EditSource::User, vec![Edit::insert(3, "c")])
            .unwrap();
        assert_eq!(b.undo_depth(), 4);
        // After a save the clean point must stay addressable.
        let dir = tempdir("coalesce");
        b.save_as(dir.join("f.txt")).unwrap();
        b.apply_typing(EditSource::User, vec![Edit::insert(4, "d")])
            .unwrap();
        assert_eq!(b.undo_depth(), 5);
        b.undo();
        assert!(!b.is_dirty());
    }

    #[test]
    fn redo_cleared_and_clean_point_lost() {
        let dir = tempdir("clean");
        let mut b = buf("a");
        b.apply(EditSource::User, vec![Edit::insert(1, "b")])
            .unwrap();
        b.save_as(dir.join("x.txt")).unwrap();
        b.undo();
        assert!(b.is_dirty());
        b.apply(EditSource::User, vec![Edit::insert(1, "c")])
            .unwrap();
        assert!(b.redo().is_none());
        b.undo();
        assert!(b.is_dirty(), "saved state is no longer reachable");
    }

    #[test]
    fn crlf_roundtrip_and_open_missing() {
        let dir = tempdir("crlf");
        let p = dir.join("w.txt");
        fs::write(&p, "a\r\nb\r\n").unwrap();
        let mut b = DocumentBuffer::open(DocId(2), &p).unwrap();
        assert_eq!(b.line_ending(), LineEnding::Crlf);
        assert_eq!(b.text(), "a\nb\n");
        b.apply(EditSource::User, vec![Edit::insert(1, "1")])
            .unwrap();
        b.save().unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "a1\r\nb\r\n");
        assert!(!b.is_dirty());

        let missing = DocumentBuffer::open(DocId(3), dir.join("new.rs")).unwrap();
        assert_eq!(missing.text(), "");
        assert!(missing.path().unwrap().ends_with("new.rs"));
    }

    #[test]
    fn save_without_path_fails() {
        let mut b = DocumentBuffer::new(DocId(9));
        assert!(matches!(b.save(), Err(BufferError::NoPath)));
        assert_eq!(b.id(), DocId(9));
    }

    #[cfg(unix)]
    #[test]
    fn save_preserves_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir("perm");
        let p = dir.join("run.sh");
        fs::write(&p, "echo").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        let mut b = DocumentBuffer::open(DocId(4), &p).unwrap();
        b.apply(EditSource::User, vec![Edit::insert(4, " hi")])
            .unwrap();
        b.save().unwrap();
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("clycody-core-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
}
