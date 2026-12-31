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

    /// Last visible line before `line` (`None` at the top).
    pub fn prev_visible(&self, line: usize) -> Option<usize> {
        let mut l = line.checked_sub(1)?;
        while let Some(h) = self.collapsed_header(l) {
            l = h;
        }
        Some(l)
    }

    /// Header of the outermost collapsed region hiding `line`.
    pub fn collapsed_header(&self, line: usize) -> Option<usize> {
        self.regions
            .iter()
            .filter(|r| r.start_line < line && line <= r.end_line && self.collapsed.contains(&r.id))
            .map(|r| r.start_line)
            .min()
    }

    /// Moves `n` visible lines from `line` (negative goes up), stopping at
    /// the first line and below `total_lines`.
    pub fn step(&self, line: usize, n: isize, total_lines: usize) -> usize {
        let mut l = self.next_visible(line).min(total_lines.saturating_sub(1));
        for _ in 0..n.unsigned_abs() {
            let next = if n < 0 {
                self.prev_visible(l)
            } else {
                Some(self.next_visible(l + 1)).filter(|x| *x < total_lines)
            };
            match next {
                Some(x) => l = x,
                None => break,
            }
        }
        l
    }

    /// Expands every collapsed region hiding `line`; returns whether any was.
    pub fn reveal(&mut self, line: usize) -> bool {
        let hiding: Vec<FoldId> = self
            .regions
            .iter()
            .filter(|r| r.start_line < line && line <= r.end_line)
            .map(|r| r.id)
            .filter(|id| self.collapsed.contains(id))
            .collect();
        for id in &hiding {
            self.collapsed.remove(id);
        }
        !hiding.is_empty()
    }

    /// Collapses every region.
    pub fn collapse_all(&mut self) {
        self.collapsed = self.regions.iter().map(|r| r.id).collect();
    }

    /// Expands every region.
    pub fn expand_all(&mut self) {
        self.collapsed.clear();
    }

    /// Whether any region is collapsed.
    pub fn any_collapsed(&self) -> bool {
        !self.collapsed.is_empty()
    }

    /// Rewrites every region (for regions an edit moved); `None` drops it.
    /// Collapsed regions stay collapsed under their new id.
    pub fn remap(&mut self, f: impl Fn(&FoldRegion) -> Option<FoldRegion>) {
        let mut collapsed = BTreeSet::new();
        let regions = self
            .regions
            .iter()
            .filter_map(|r| {
                let new = f(r)?;
                if self.collapsed.contains(&r.id) {
                    collapsed.insert(new.id);
                }
                Some(new)
            })
            .collect();
        self.collapsed = collapsed;
        self.set_regions(regions);
    }

    /// Rewrites collapsed ids (for ids derived from positions that an edit
    /// moved); `None` forgets the id.
    pub fn remap_collapsed(&mut self, f: impl Fn(FoldId) -> Option<FoldId>) {
        self.collapsed = self.collapsed.iter().filter_map(|id| f(*id)).collect();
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

/// Indentation-based regions: a line heads a region when the next non-blank
/// line is indented deeper; the region runs to the last deeper line.
/// Returned as `(start_line, end_line)`.
pub fn indent_regions<'a>(
    lines: impl IntoIterator<Item = &'a str>,
    tab_width: usize,
) -> Vec<(usize, usize)> {
    let tab_width = tab_width.max(1);
    // Indent width, or `None` for blank lines.
    let indents: Vec<Option<usize>> = lines
        .into_iter()
        .map(|l| {
            let mut w = 0;
            for c in l.chars() {
                match c {
                    ' ' => w += 1,
                    '\t' => w += tab_width - w % tab_width,
                    c if c.is_whitespace() => {}
                    _ => return Some(w),
                }
            }
            None
        })
        .collect();
    let mut out = Vec::new();
    // Open headers: (line, indent).
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut last_text = 0;
    for (i, indent) in indents.iter().enumerate() {
        let Some(indent) = *indent else { continue };
        while let Some(&(start, w)) = stack.last() {
            if indent > w {
                break;
            }
            stack.pop();
            if last_text > start {
                out.push((start, last_text));
            }
        }
        stack.push((i, indent));
        last_text = i;
    }
    while let Some((start, _)) = stack.pop() {
        if last_text > start {
            out.push((start, last_text));
        }
    }
    out.sort_unstable();
    out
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
    fn stepping_and_revealing() {
        let mut f = state();
        f.toggle(1); // hides 2..=6
        assert_eq!(f.prev_visible(7), Some(1));
        assert_eq!(f.prev_visible(0), None);
        assert_eq!(f.collapsed_header(4), Some(1));
        assert_eq!(f.step(0, 3, 10), 8);
        assert_eq!(f.step(9, -3, 10), 1);
        assert_eq!(f.step(8, 5, 10), 9, "stops at the end");
        assert_eq!(f.step(4, 0, 10), 7, "a hidden start snaps forward");
        f.toggle(2);
        assert!(f.reveal(4));
        assert!(!f.is_hidden(4) && !f.any_collapsed());
        assert!(!f.reveal(4));
        f.collapse_all();
        assert!(f.is_collapsed(1) && f.is_collapsed(2));
        f.remap_collapsed(|id| (id == 2).then_some(2));
        assert!(!f.is_collapsed(1) && f.is_collapsed(2));
        f.expand_all();
        assert!(!f.any_collapsed());
        f.toggle(1);
        f.remap(|r| {
            (r.id != 2).then_some(FoldRegion {
                id: r.id + 10,
                start_line: r.start_line + 1,
                ..*r
            })
        });
        assert_eq!(
            f.regions().iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![11]
        );
        assert!(f.is_collapsed(11) && f.is_hidden(3));
    }

    #[test]
    fn indentation_regions() {
        let text = "a:\n  b\n\n  c:\n    d\n  e\nf\n\tg\n\t\th\n";
        assert_eq!(
            indent_regions(text.lines(), 4),
            vec![(0, 5), (3, 4), (6, 8), (7, 8)],
            "blank lines inside stay, trailing ones do not"
        );
        assert!(indent_regions("x\ny\n".lines(), 4).is_empty());
        assert_eq!(indent_regions("a\n  b\n\n".lines(), 4), vec![(0, 1)]);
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
