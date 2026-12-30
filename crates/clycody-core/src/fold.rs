//! Fold regions, collapsed state and visual-row ↔ document-line projection.
//!
//! Folding never mutates the buffer: rendering and mouse hit-testing map
//! visible rows to document lines through [`FoldState`].

use std::collections::BTreeSet;

/// Fold identifier (stable while the region exists).
pub type FoldId = u64;

/// Origin of a fold region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    /// Syntax-tree block.
    AstBlock,
    /// Indentation block.
    Indent,
    /// Consecutive imports.
    ImportGroup,
    /// Comment block.
    Comment,
}

/// Lines `start_line..=end_line`; collapsing hides `start_line+1..=end_line`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldRegion {
    /// Identifier.
    pub id: FoldId,
    /// Header line (stays visible).
    pub start_line: usize,
    /// Last line, inclusive.
    pub end_line: usize,
    /// Origin.
    pub kind: FoldKind,
}

/// Fold regions of one document plus which are collapsed.
#[derive(Debug, Clone, Default)]
pub struct FoldState {
    regions: Vec<FoldRegion>,
    collapsed: BTreeSet<FoldId>,
}

impl FoldState {
    /// Replaces the regions; collapsed ids that no longer exist are dropped.
    pub fn set_regions(&mut self, mut regions: Vec<FoldRegion>) {
        regions.retain(|r| r.end_line > r.start_line);
        regions.sort_by_key(|r| (r.start_line, std::cmp::Reverse(r.end_line)));
        self.collapsed
            .retain(|id| regions.iter().any(|r| r.id == *id));
        self.regions = regions;
    }

    /// All regions, sorted by start line (outermost first).
    pub fn regions(&self) -> &[FoldRegion] {
        &self.regions
    }

    /// Whether region `id` is collapsed.
    pub fn is_collapsed(&self, id: FoldId) -> bool {
        self.collapsed.contains(&id)
    }

    /// Toggles region `id`.
    pub fn toggle(&mut self, id: FoldId) {
        if !self.collapsed.remove(&id) && self.regions.iter().any(|r| r.id == id) {
            self.collapsed.insert(id);
        }
    }

    /// Outermost region whose header is `line`.
    pub fn region_at_line(&self, line: usize) -> Option<FoldRegion> {
        self.regions.iter().copied().find(|r| r.start_line == line)
    }

    /// Toggles the region headed at `line`; returns false if there is none.
    pub fn toggle_at_line(&mut self, line: usize) -> bool {
        match self.region_at_line(line) {
            Some(r) => {
                self.toggle(r.id);
                true
            }
            None => false,
        }
    }

    /// Whether `line` is hidden inside a collapsed region.
    pub fn is_hidden(&self, line: usize) -> bool {
        self.regions
            .iter()
            .any(|r| r.start_line < line && line <= r.end_line && self.collapsed.contains(&r.id))
    }

    /// First visible line at or after `line`.
    pub fn next_visible(&self, mut line: usize) -> usize {
        while let Some(r) = self
            .regions
            .iter()
            .filter(|r| r.start_line < line && line <= r.end_line && self.collapsed.contains(&r.id))
            .max_by_key(|r| r.end_line)
        {
            line = r.end_line + 1;
        }
        line
    }

    /// Visible document lines starting at `first` (snapped forward if hidden),
    /// at most `count`, below `total_lines`.
    pub fn visible_lines(&self, first: usize, count: usize, total_lines: usize) -> Vec<usize> {
        let mut out = Vec::with_capacity(count);
        let mut line = self.next_visible(first);
        while out.len() < count && line < total_lines {
            out.push(line);
            line = self.next_visible(line + 1);
        }
        out
    }

    /// Document line shown at visual `row` when `first` is the top line.
    pub fn visual_row_to_doc_line(
        &self,
        first: usize,
        row: usize,
        total_lines: usize,
    ) -> Option<usize> {
        self.visible_lines(first, row + 1, total_lines)
            .get(row)
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(id: FoldId, s: usize, e: usize) -> FoldRegion {
        FoldRegion {
            id,
            start_line: s,
            end_line: e,
            kind: FoldKind::Indent,
        }
    }

    fn state() -> FoldState {
        let mut f = FoldState::default();
        f.set_regions(vec![region(2, 3, 4), region(1, 1, 6), region(3, 8, 8)]);
        f
    }

    #[test]
    fn set_regions_sorts_and_drops_empty() {
        let f = state();
        assert_eq!(
            f.regions().iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(f.region_at_line(1).unwrap().id, 1);
        assert!(f.region_at_line(2).is_none());
    }

    #[test]
    fn projection_with_nested_folds() {
        let mut f = state();
        assert_eq!(f.visible_lines(0, 4, 10), vec![0, 1, 2, 3]);
        f.toggle(2);
        assert!(f.is_collapsed(2));
        assert_eq!(f.visible_lines(0, 5, 10), vec![0, 1, 2, 3, 5]);
        assert!(f.toggle_at_line(1));
        assert!(f.is_hidden(3) && !f.is_hidden(1) && !f.is_hidden(7));
        assert_eq!(f.visible_lines(0, 5, 10), vec![0, 1, 7, 8, 9]);
        assert_eq!(f.visual_row_to_doc_line(0, 2, 10), Some(7));
        assert_eq!(
            f.visual_row_to_doc_line(4, 0, 10),
            Some(7),
            "hidden first line snaps forward"
        );
        assert_eq!(f.visual_row_to_doc_line(0, 9, 10), None);
        assert!(!f.toggle_at_line(0));
    }

    #[test]
    fn stale_collapsed_ids_dropped() {
        let mut f = state();
        f.toggle(1);
        f.toggle(99); // unknown id is ignored
        assert!(!f.is_collapsed(99));
        f.set_regions(vec![region(5, 0, 2)]);
        assert!(!f.is_collapsed(1));
        f.toggle(5);
        f.toggle(5);
        assert!(!f.is_collapsed(5));
    }
}
