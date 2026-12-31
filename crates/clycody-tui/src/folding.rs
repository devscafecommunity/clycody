//! Code folding: fold regions per document (syntax tree or indentation),
//! collapsed state per view, and the keys and clicks that change it.
//!
//! Collapsed regions are identified by their header line, so edits shift
//! them (see [`App::shift_folds`]) and a re-computation keeps every region
//! whose header still exists.

use clycody_config::FoldMode;
use clycody_core::fold::{FoldKind, FoldRegion, FoldState, indent_regions};
use clycody_core::{DocId, DocVersion, DocumentBuffer, Selection};
use std::time::{Duration, Instant};

use clycody_layout::TabId;

use crate::app::App;

/// Documents with more lines recompute folds only once typing pauses;
/// meanwhile the regions are shifted through each edit.
const FOLD_DEBOUNCE_LINES: usize = 2000;
/// Pause before recomputing the folds of a large document.
pub(crate) const FOLD_DEBOUNCE: Duration = Duration::from_millis(200);

/// Fold state of one view.
#[derive(Debug, Clone, Default)]
pub struct ViewFolds {
    /// Regions and which are collapsed.
    pub state: FoldState,
    /// Document version and mode the regions were computed for.
    synced: Option<(DocVersion, FoldMode)>,
    /// When the regions went out of date (large documents only).
    pub(crate) stale_since: Option<Instant>,
}

/// Line-count change made by one edit: at `line`, `removed` line breaks
/// were deleted and `added` inserted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineShift {
    pub line: usize,
    /// The edit starts at column 0 (a pure insertion there pushes `line` down).
    pub at_line_start: bool,
    pub removed: usize,
    pub added: usize,
}

/// New last line for a region ending at `end` after `s`.
fn shift_end(end: usize, s: LineShift) -> usize {
    if end < s.line {
        end
    } else if end <= s.line + s.removed {
        s.line + s.added
    } else {
        end + s.added - s.removed
    }
}

/// New header line for `header` after `shift`, or `None` if its line was
/// merged away.
fn shift_line(header: usize, s: LineShift) -> Option<usize> {
    if header == s.line && s.at_line_start && s.removed == 0 {
        Some(header + s.added)
    } else if header <= s.line {
        Some(header)
    } else if header <= s.line + s.removed {
        None
    } else {
        Some(header + s.added - s.removed)
    }
}

/// Fold regions of `buf` for `mode`; ids are the header lines.
fn regions(app: &App, doc: DocId, buf: &DocumentBuffer, mode: FoldMode) -> Vec<FoldRegion> {
    let syntax = app.syntax.get(&doc).filter(|s| s.syntax.is_parsed());
    let ranges: Vec<(usize, usize, FoldKind)> = match (mode, syntax) {
        (FoldMode::Off, _) => Vec::new(),
        (FoldMode::Auto, Some(s)) => s
            .syntax
            .fold_ranges(buf.rope())
            .into_iter()
            .map(|(a, b, comment)| {
                (
                    a,
                    b,
                    if comment {
                        FoldKind::Comment
                    } else {
                        FoldKind::AstBlock
                    },
                )
            })
            .collect(),
        _ => {
            let lines: Vec<String> = (0..buf.len_lines()).map(|l| buf.line_text(l)).collect();
            indent_regions(lines.iter().map(String::as_str), app.cfg.tab_width)
                .into_iter()
                .map(|(a, b)| (a, b, FoldKind::Indent))
                .collect()
        }
    };
    ranges
        .into_iter()
        .map(|(start_line, end_line, kind)| FoldRegion {
            id: start_line as u64,
            start_line,
            end_line,
            kind,
        })
        .collect()
}

impl App {
    /// Fold state of `tab`, if it has any regions.
    pub fn folds(&self, tab: TabId) -> Option<&FoldState> {
        self.folds.get(&tab).map(|f| &f.state)
    }

    /// Recomputes `tab`'s regions when its document changed, and unfolds
    /// whatever hides the cursor. Call after the document was parsed.
    pub(crate) fn sync_folds(&mut self, tab: TabId, doc: DocId) {
        let Some(buf) = self.docs.get(&doc) else {
            return;
        };
        let key = (buf.version(), self.cfg.fold_mode);
        let f = self.folds.entry(tab).or_default();
        if f.synced != Some(key) {
            // Large documents wait for a pause, unless the mode changed or
            // nothing was computed yet.
            let wait = buf.len_lines() > FOLD_DEBOUNCE_LINES
                && f.synced.is_some_and(|(_, mode)| mode == key.1);
            let since = *f.stale_since.get_or_insert_with(Instant::now);
            if !wait || since.elapsed() >= FOLD_DEBOUNCE {
                let regions = regions(self, doc, buf, key.1);
                let f = self.folds.entry(tab).or_default();
                f.state.set_regions(regions);
                f.synced = Some(key);
                f.stale_since = None;
            }
        }
        let head_line = self
            .views
            .get(&tab)
            .map(|v| buf.char_to_line_col(v.sel.head).0);
        if let (Some(line), Some(f)) = (head_line, self.folds.get_mut(&tab)) {
            f.state.reveal(line);
        }
    }

    /// Moves collapsed headers of every view of `doc` through `shifts`.
    pub(crate) fn shift_folds(&mut self, doc: DocId, shifts: &[LineShift]) {
        let tabs: Vec<TabId> = self
            .views
            .keys()
            .copied()
            .filter(|t| self.doc_of(*t) == Some(doc))
            .collect();
        for tab in tabs {
            if let Some(f) = self.folds.get_mut(&tab) {
                f.state.remap(|r| {
                    let start = shifts
                        .iter()
                        .try_fold(r.start_line, |h, s| shift_line(h, *s))?;
                    let end = shifts.iter().fold(r.end_line, |e, s| shift_end(e, *s));
                    Some(FoldRegion {
                        id: start as u64,
                        start_line: start,
                        end_line: end,
                        kind: r.kind,
                    })
                });
            }
        }
    }

    /// When large documents' folds are due for recomputation.
    pub(crate) fn fold_deadline(&self) -> Option<Instant> {
        self.folds
            .values()
            .filter_map(|f| f.stale_since)
            .min()
            .map(|t| t + FOLD_DEBOUNCE)
    }

    /// Lets a vertical move skip lines hidden by folds.
    pub(crate) fn skip_folded(
        &self,
        tab: TabId,
        buf: &DocumentBuffer,
        old: Selection,
        new: Selection,
    ) -> Selection {
        let Some(f) = self.folds(tab) else {
            return new;
        };
        let (old_line, line) = (
            buf.char_to_line_col(old.head).0,
            buf.char_to_line_col(new.head).0,
        );
        let Some(header) = f.collapsed_header(line) else {
            return new;
        };
        let target = if line > old_line {
            Some(f.next_visible(line)).filter(|l| *l < buf.len_lines())
        } else {
            None
        };
        // Nothing visible below: stay on the header.
        let target = target.unwrap_or(header);
        new.vertical(buf, target as isize - line as isize, new.anchor != new.head)
    }

    /// Folds or unfolds the region at the cursor: the one headed by the
    /// cursor line, else the innermost one containing it.
    pub(crate) fn toggle_fold(&mut self) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let buf = &self.docs[&doc];
        let line = buf.char_to_line_col(self.views[&tab].sel.head).0;
        let Some(f) = self.folds.get_mut(&tab).map(|f| &mut f.state) else {
            return;
        };
        if f.toggle_at_line(line) {
            return;
        }
        let inner = f
            .regions()
            .iter()
            .filter(|r| r.start_line < line && line <= r.end_line)
            .max_by_key(|r| r.start_line)
            .copied();
        match inner {
            Some(r) => {
                f.toggle(r.id);
                let at =
                    buf.line_col_to_char(r.start_line, buf.line_text(r.start_line).chars().count());
                self.set_selection(tab, Selection::point(at));
            }
            None => self.info("Nothing to fold here"),
        }
    }

    /// Collapses (or expands) every region of the active view.
    pub(crate) fn fold_all(&mut self, collapse: bool) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let Some(f) = self.folds.get_mut(&tab).map(|f| &mut f.state) else {
            return;
        };
        if !collapse {
            f.expand_all();
            return;
        }
        f.collapse_all();
        // Keep the cursor visible: move it to the header that hides it.
        let buf = &self.docs[&doc];
        let head = self.views[&tab].sel.head;
        if let Some(h) = f.collapsed_header(buf.char_to_line_col(head).0) {
            let at = buf.line_col_to_char(h, buf.line_text(h).chars().count());
            self.set_selection(tab, Selection::point(at));
        }
    }

    /// Toggles the region headed at document `line` (gutter click). Returns
    /// whether there was one.
    pub(crate) fn toggle_fold_at(&mut self, tab: TabId, line: usize) -> bool {
        self.folds
            .get_mut(&tab)
            .is_some_and(|f| f.state.toggle_at_line(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_follow_edits() {
        let s = |line, removed, added| LineShift {
            line,
            at_line_start: false,
            removed,
            added,
        };
        assert_eq!(shift_line(5, s(2, 0, 3)), Some(8), "lines added above");
        assert_eq!(shift_line(5, s(2, 2, 0)), Some(3), "lines removed above");
        assert_eq!(shift_line(5, s(3, 2, 0)), None, "its line was merged away");
        assert_eq!(
            shift_line(5, s(5, 1, 0)),
            Some(5),
            "edits on the header line keep it"
        );
        assert_eq!(
            shift_line(5, s(7, 0, 9)),
            Some(5),
            "edits below do not matter"
        );
        let at_start = LineShift {
            line: 5,
            at_line_start: true,
            removed: 0,
            added: 2,
        };
        assert_eq!(
            shift_line(5, at_start),
            Some(7),
            "lines inserted before the header"
        );
    }
}
