//! Edit operations, edit sources and undo/redo groups.

use crate::buffer::DocVersion;

/// Identifier of an undo group, unique within one buffer.
pub type GroupId = u64;

/// Half-open range `start..end` of char indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CharRange {
    /// First char included.
    pub start: usize,
    /// First char excluded.
    pub end: usize,
}

impl CharRange {
    /// Builds a range, swapping the bounds if they are reversed.
    pub fn new(a: usize, b: usize) -> Self {
        Self {
            start: a.min(b),
            end: a.max(b),
        }
    }

    /// Empty range at `at`.
    pub fn point(at: usize) -> Self {
        Self { start: at, end: at }
    }

    /// Number of chars covered.
    pub fn len(self) -> usize {
        self.end - self.start
    }

    /// True when the range covers no chars.
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// Replace `range` with `text`. Insertions use an empty range, deletions an empty text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Range replaced, in the document as it is when this edit is applied.
    pub range: CharRange,
    /// Replacement text (may be empty).
    pub text: String,
}

impl Edit {
    /// Insert `text` at `at`.
    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self {
            range: CharRange::point(at),
            text: text.into(),
        }
    }

    /// Delete `range`.
    pub fn delete(range: CharRange) -> Self {
        Self {
            range,
            text: String::new(),
        }
    }

    /// Replace `range` with `text`.
    pub fn replace(range: CharRange, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

/// Who produced an edit group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditSource {
    /// Typed or commanded by the user.
    User,
    /// Formatting returned by a language server.
    LspFormat,
    /// Hunks accepted from an agent job.
    AgentJob(u64),
}

/// An edit as applied, keeping the removed text so it can be inverted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedEdit {
    pub(crate) start: usize,
    pub(crate) removed: String,
    pub(crate) inserted: String,
}

impl AppliedEdit {
    pub(crate) fn inserted_len(&self) -> usize {
        self.inserted.chars().count()
    }

    pub(crate) fn removed_len(&self) -> usize {
        self.removed.chars().count()
    }
}

/// A batch of edits undone/redone as one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoGroup {
    /// Group identifier.
    pub id: GroupId,
    /// Producer of the edits.
    pub source: EditSource,
    /// Document version before the group.
    pub base_version: DocVersion,
    /// Document version after the group (last apply/redo).
    pub after_version: DocVersion,
    pub(crate) edits: Vec<AppliedEdit>,
    pub(crate) coalescable: bool,
}

impl UndoGroup {
    /// Number of edits in the group.
    pub fn edit_count(&self) -> usize {
        self.edits.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_normalizes_and_measures() {
        let r = CharRange::new(7, 3);
        assert_eq!(r, CharRange { start: 3, end: 7 });
        assert_eq!(r.len(), 4);
        assert!(!r.is_empty());
        assert!(CharRange::point(5).is_empty());
    }

    #[test]
    fn edit_constructors() {
        assert_eq!(Edit::insert(2, "x").range, CharRange::point(2));
        assert!(Edit::delete(CharRange::new(1, 4)).text.is_empty());
        assert_eq!(Edit::replace(CharRange::new(0, 1), "y").text, "y");
    }
}
