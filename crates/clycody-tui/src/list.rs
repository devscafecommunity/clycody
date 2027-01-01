//! What tabs that show a list have in common: the selected row, the scroll
//! position, the buttons at the top and opening the tab.

use clycody_layout::{PaneId, Rect, TabContent};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};

/// Selected row and scroll position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListPos {
    /// Selected row.
    pub selected: usize,
    /// First row on screen.
    pub scroll: usize,
    reveal: bool,
}

impl ListPos {
    /// Selects `row` of `len`, or the next one going `by` if it is a
    /// heading. Past the last one, the last that can be selected.
    pub(crate) fn select(
        &mut self,
        row: usize,
        by: isize,
        len: usize,
        heading: impl Fn(usize) -> bool,
    ) {
        let real = |i: &usize| *i < len && !heading(*i);
        let start = row.min(len.saturating_sub(1));
        let on = std::iter::successors(Some(start), |i| i.checked_add_signed(by));
        let found = on.take_while(|i| *i < len).find(real);
        let near = || (0..start).rev().find(real).or_else(|| (0..len).find(real));
        self.selected = found.or_else(near).unwrap_or(0);
        self.reveal = true;
    }

    /// Brings the selected row back into view in the next frame.
    pub(crate) fn reveal(&mut self) {
        self.reveal = true;
    }

    /// Clamps the scroll position for `len` rows, `page` at a time.
    pub(crate) fn place(&mut self, len: usize, page: usize) {
        if std::mem::take(&mut self.reveal) {
            let top = (self.selected + 1).saturating_sub(page);
            // The first row brings its heading along.
            let bottom = if self.selected <= 1 { 0 } else { self.selected };
            self.scroll = self.scroll.clamp(top.min(bottom), bottom);
        }
        self.scroll = self.scroll.min(len.saturating_sub(page));
    }

    pub(crate) fn wheel(&mut self, n: isize) {
        self.scroll = self.scroll.saturating_add_signed(n);
    }
}

/// Areas of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListLayout {
    /// Title and buttons.
    pub top: Rect,
    /// Rows.
    pub list: Rect,
    /// Keys.
    pub hint: Rect,
}

/// Divides a tab's body.
pub fn layout(body: Rect) -> ListLayout {
    let (top, rest) = body.take_top(body.h.min(1));
    let (list, hint) = rest.take_bottom(u16::from(rest.h > 6));
    ListLayout { top, list, hint }
}

/// Where buttons are in the top row, right-aligned; none if they do not fit.
pub fn buttons<B: Copy>(top: Rect, all: &[(B, &'static str)]) -> Vec<(B, Rect, &'static str)> {
    let width = |l: &str| l.width() as u16 + 1;
    let total: u16 = all.iter().map(|(_, l)| width(l)).sum();
    if top.w < total + 12 {
        return Vec::new();
    }
    let mut x = top.right() - total;
    let place = |&(button, label): &(B, &'static str)| {
        let rect = Rect::new(x, top.y, width(label) - 1, 1);
        x += width(label);
        (button, rect, label)
    };
    all.iter().map(place).collect()
}

impl App {
    /// Whether the keyboard is in the tab showing `content`.
    pub(crate) fn tab_has_keys(&self, content: TabContent) -> bool {
        self.focus == Focus::Editor && self.content_in(self.ws.focused()) == Some(content)
    }

    /// The pane where `content` is on screen.
    pub(crate) fn pane_showing(&self, content: TabContent) -> Option<PaneId> {
        let mut panes = self.ws.panes();
        let shows = |t: &clycody_layout::Tab| t.content == content;
        let pane = panes.find(|p| p.active_tab().is_some_and(shows));
        pane.map(|p| p.id)
    }

    /// Goes to the tab showing `content`, opening it if there is none.
    pub(crate) fn show_tab(&mut self, content: TabContent) {
        self.remember_tab();
        let open = self.ws.tabs().find(|(_, t)| t.content == content);
        match open.map(|(p, t)| (p, t.id)) {
            Some((pane, tab)) => drop(self.ws.activate(pane, tab)),
            None => drop(self.ws.open(self.document_pane(), content)),
        }
        self.focus = Focus::Editor;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_are_skipped() {
        // Rows 0 and 3 are headings.
        let heading = |i: usize| i == 0 || i == 3;
        let mut p = ListPos::default();
        for (row, by, want) in [(0, 1, 1), (3, 1, 4), (3, -1, 2), (0, -1, 1), (99, 1, 4)] {
            p.select(row, by, 5, heading);
            assert_eq!(p.selected, want, "{row} {by}");
        }
        p.select(3, 1, 4, heading);
        assert_eq!(p.selected, 2, "a heading at the end");
        p.select(7, 1, 0, heading);
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn the_selected_row_stays_in_view() {
        let mut p = ListPos::default();
        p.select(9, 1, 20, |_| false);
        p.place(20, 5);
        assert_eq!(p.scroll, 5);
        p.wheel(100);
        p.place(20, 5);
        assert_eq!(p.scroll, 15, "scrolling leaves it");
        p.select(1, 1, 20, |_| false);
        p.place(20, 5);
        assert_eq!(p.scroll, 0);
    }
}
