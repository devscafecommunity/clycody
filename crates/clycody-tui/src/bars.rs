//! Scrollbars and the minimap: sliders to drag with the mouse.
//!
//! Editors give up columns (and a row) for theirs, so no text is hidden.
//! The other lists draw one over their last column when they overflow.

use std::collections::HashMap;

use clycody_core::{DocId, DocVersion, DocumentBuffer};
use clycody_layout::{HitTarget, PaneId, Rect, TabContent, TabId};
use clycody_syntax::Highlight;

use crate::app::{App, Focus};
use crate::editor;
use crate::git_ui;

/// Columns of the minimap.
const MAP_WIDTH: u16 = 10;
/// Narrower panes show no minimap.
const MAP_MIN_PANE: u16 = 80;
/// Document lines per minimap row (a braille cell is four dots high).
const MAP_LINES: usize = 4;
/// Text columns per braille dot.
const MAP_COLS: usize = 4;
/// Longer stretches of text (minified files) are drawn without colours.
const MAP_MAX_CHARS: usize = 64 << 10;

/// What a slider scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scrolls {
    /// Lines of an editor.
    Lines(PaneId, TabId),
    /// Columns of an editor.
    Columns(PaneId, TabId),
    /// A Markdown preview.
    Preview(PaneId, TabId),
    /// Columns of a Markdown preview.
    PreviewColumns(PaneId, TabId),
    /// The explorer.
    Explorer,
    /// The list in the bottom panel.
    Panel,
    /// The files of the Git tab.
    GitFiles,
    /// The diff of the Git tab.
    GitDiff,
    /// The matches in the Search tab.
    Search,
    /// The list of the Tunnels tab.
    Tunnels,
    /// The list of the Docker tab.
    Docker,
}

impl Scrolls {
    /// Whether it scrolls sideways.
    pub fn sideways(self) -> bool {
        matches!(self, Self::Columns(..) | Self::PreviewColumns(..))
    }

    /// The editor or preview it belongs to.
    fn pane(self) -> Option<PaneId> {
        match self {
            Self::Lines(p, _)
            | Self::Columns(p, _)
            | Self::Preview(p, _)
            | Self::PreviewColumns(p, _) => Some(p),
            _ => None,
        }
    }
}

/// A slider placed this frame. Lengths are in cells along its axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    /// Effect.
    pub scrolls: Scrolls,
    /// Whole track.
    pub rect: Rect,
    /// First cell of the thumb.
    pub start: u16,
    /// Length of the thumb.
    pub len: u16,
    /// Last scroll position.
    pub max: usize,
    /// The minimap, for the bar that is one.
    pub map: Option<Map>,
    /// Farthest `start`.
    travel: u16,
    /// Lines, columns or rows on screen.
    page: usize,
}

/// Contents of a minimap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    /// First document line shown.
    first: usize,
    /// Braille cells, row by row, with the most common highlight in each.
    pub cells: Vec<(char, Option<Highlight>)>,
}

/// Cells of a minimap and what they were made from.
type CachedMap = ((DocId, DocVersion, usize, u16), Map);

/// A drag in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BarDrag {
    scrolls: Scrolls,
    map: bool,
    /// Where the thumb was grabbed; `None` until the drag starts.
    grab: Option<u16>,
}

/// Space an editor gives up this frame.
#[derive(Debug, Clone, Copy)]
struct Strip {
    pane: PaneId,
    tab: TabId,
    doc: DocId,
    map: Rect,
    vertical: Rect,
    horizontal: Rect,
}

/// Sliders and their caches.
#[derive(Debug, Default)]
pub(crate) struct Bars {
    pub(crate) placed: Vec<Bar>,
    strips: Vec<Strip>,
    maps: HashMap<TabId, CachedMap>,
    /// Longest line of each document, in chars.
    longest: HashMap<DocId, (DocVersion, usize)>,
}

/// Rounded `a * b / c`.
fn scale(a: usize, b: usize, c: usize) -> usize {
    (a * b + c / 2) / c.max(1)
}

impl Bar {
    /// Plain scrollbar for `total` items with `page` on screen, or `None` if
    /// everything fits.
    fn new(scrolls: Scrolls, rect: Rect, total: usize, page: usize, scroll: usize) -> Option<Self> {
        let track = rect.w.max(rect.h);
        let max = total.checked_sub(page).filter(|m| *m > 0)?;
        if rect.is_empty() || track < 2 {
            return None;
        }
        let len = scale(track as usize, page, total).clamp(1, track as usize - 1) as u16;
        let travel = track - len;
        Some(Self {
            scrolls,
            rect,
            start: scale(scroll.min(max), travel as usize, max) as u16,
            len,
            max,
            map: None,
            travel,
            page,
        })
    }

    /// Minimap of an editor of `total` lines.
    fn minimap(scrolls: Scrolls, rect: Rect, total: usize, page: usize, scroll: usize) -> Self {
        let max = total.saturating_sub(page);
        let hidden = total.saturating_sub(rect.h as usize * MAP_LINES);
        let scroll = scroll.min(max);
        // Long documents slide under the minimap as the editor scrolls.
        let first = scale(scroll, hidden, max);
        Self {
            scrolls,
            rect,
            start: ((scroll - first.min(scroll)) / MAP_LINES) as u16,
            len: page.min(total).div_ceil(MAP_LINES) as u16,
            max,
            map: Some(Map {
                first,
                cells: Vec::new(),
            }),
            travel: ((max - hidden.min(max)) / MAP_LINES) as u16,
            page,
        }
    }

    /// Whether the thumb covers cell `i` of the track.
    pub fn on_thumb(&self, i: u16) -> bool {
        (self.start..self.start + self.len).contains(&i)
    }

    /// Scroll position that puts the thumb at `start`.
    fn scroll_at(&self, start: u16) -> usize {
        scale(
            start.min(self.travel) as usize,
            self.max,
            self.travel as usize,
        )
    }

    /// Cell of the track under the pointer (clamped).
    fn cell(&self, col: u16, row: u16) -> u16 {
        let r = self.rect;
        if self.scrolls.sideways() {
            col.clamp(r.x, r.right() - 1) - r.x
        } else {
            row.clamp(r.y, r.bottom() - 1) - r.y
        }
    }
}

/// Draws lines `first..` of a document as braille, `rows` cells high.
fn draw_map(app: &App, doc: DocId, buf: &DocumentBuffer, first: usize, rows: u16) -> Map {
    let last = (first + rows as usize * MAP_LINES).min(buf.len_lines());
    let start = buf.line_to_char(first);
    let end = if last < buf.len_lines() {
        buf.line_to_char(last)
    } else {
        buf.len_chars()
    };
    let kinds = app
        .syntax
        .get(&doc)
        .filter(|_| end - start <= MAP_MAX_CHARS)
        .map(|s| s.syntax.highlights(buf.rope(), start..end))
        .unwrap_or_default();
    let width = MAP_WIDTH as usize;
    let size = rows as usize * width;
    let mut dots = vec![0u8; size];
    let mut votes: Vec<Vec<(Highlight, usize)>> = vec![Vec::new(); size];
    for line in first..last {
        let (row, y) = ((line - first) / MAP_LINES, (line - first) % MAP_LINES);
        let from = buf.line_to_char(line) - start;
        let mut col = 0;
        for (i, c) in buf.rope().line(line).chars().enumerate() {
            let x = col / MAP_COLS;
            if x >= width * 2 {
                break;
            }
            col += editor::char_width(c, col, app.cfg.tab_width);
            if c.is_whitespace() {
                continue;
            }
            let cell = row * width + x / 2;
            dots[cell] |= dot(x % 2, y);
            if let Some(kind) = kinds.get(from + i).copied().flatten() {
                match votes[cell].iter_mut().find(|(k, _)| *k == kind) {
                    Some((_, n)) => *n += 1,
                    None => votes[cell].push((kind, 1)),
                }
            }
        }
    }
    let cells = dots
        .into_iter()
        .zip(votes)
        .map(|(d, v)| {
            let glyph = char::from_u32(0x2800 + u32::from(d)).unwrap_or(' ');
            let kind = v.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k);
            (if d == 0 { ' ' } else { glyph }, kind)
        })
        .collect();
    Map { first, cells }
}

/// Bit of braille dot `(x, y)`: Unicode numbers the first three rows down
/// each column, then the fourth row.
fn dot(x: usize, y: usize) -> u8 {
    const BITS: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
    BITS[x][y]
}

impl App {
    /// Sliders placed this frame.
    pub fn bars(&self) -> &[Bar] {
        &self.bars.placed
    }

    /// Longest line of `doc` in chars, or in display columns for the lines
    /// on screen (the difference is tabs and wide characters).
    fn longest_line(&mut self, doc: DocId, tab: TabId, rows: u16) -> usize {
        let buf = &self.docs[&doc];
        let version = buf.version();
        let known = self.bars.longest.get(&doc).filter(|(v, _)| *v == version);
        let chars = known.map(|(_, n)| *n).unwrap_or_else(|| {
            let lines = buf.rope().lines();
            lines.map(|l| l.len_chars()).max().unwrap_or(0)
        });
        self.bars.longest.insert(doc, (version, chars));
        let top = self.views.get(&tab).map_or(0, |v| v.scroll_line);
        let shown = (top..buf.len_lines().min(top + rows as usize))
            .map(|l| editor::display_col(&buf.line_text(l), usize::MAX, self.cfg.tab_width))
            .max();
        chars.saturating_sub(1).max(shown.unwrap_or(0))
    }

    /// Takes the room for sliders from the editors' text areas.
    pub(crate) fn reserve_bars(&mut self) {
        self.bars.strips.clear();
        let docs = &self.docs;
        self.bars.longest.retain(|d, _| docs.contains_key(d));
        for i in 0..self.frame.panes.len() {
            let (pane, body) = (self.frame.panes[i].pane, self.frame.panes[i].body);
            let tab = self.ws.pane(pane).and_then(|p| p.active_tab());
            let Some((tab, doc)) = tab.and_then(|t| match t.content {
                TabContent::Document(doc) => Some((t.id, doc)),
                _ => None,
            }) else {
                continue;
            };
            let Some(lines) = self.docs.get(&doc).map(DocumentBuffer::len_lines) else {
                continue;
            };
            let right = |r: Rect, n: u16| {
                let n = n.min(r.w);
                let rest = Rect::new(r.x, r.y, r.w - n, r.h);
                (rest, Rect::new(r.x + rest.w, r.y, n, r.h))
            };
            let scrolls = lines > body.h as usize && body.w > 20;
            let (text, vertical) = right(body, u16::from(scrolls));
            let mapped = self.cfg.minimap && body.w >= MAP_MIN_PANE;
            let (text, map) = right(text, if mapped { MAP_WIDTH } else { 0 });
            let room = text.w.saturating_sub(editor::gutter_width(lines)) as usize;
            let wide = body.h > 4 && self.longest_line(doc, tab, body.h) > room;
            let (text, horizontal) = text.take_bottom(u16::from(wide));
            self.frame.panes[i].body = text;
            self.bars.strips.push(Strip {
                pane,
                tab,
                doc,
                map,
                vertical,
                horizontal,
            });
        }
    }

    /// Places every slider, once scroll positions are final.
    pub(crate) fn prepare_bars(&mut self) {
        let mut bars: Vec<Bar> = Vec::new();
        let strips = std::mem::take(&mut self.bars.strips);
        for s in &strips {
            let (Some(view), Some(pl)) = (self.views.get(&s.tab), self.frame.pane(s.pane)) else {
                continue;
            };
            let (view, body) = (*view, pl.body);
            let total = self.docs[&s.doc].len_lines();
            let page = body.h as usize;
            let lines = Scrolls::Lines(s.pane, s.tab);
            bars.extend(Bar::new(lines, s.vertical, total, page, view.scroll_line));
            if !s.map.is_empty() {
                let mut bar = Bar::minimap(lines, s.map, total, page, view.scroll_line);
                bar.map = bar.map.map(|m| self.cached_map(s, m.first));
                bars.push(bar);
            }
            if !s.horizontal.is_empty() {
                let page = body.w.saturating_sub(editor::gutter_width(total)) as usize;
                // One more column: the cursor can stand after the last char.
                let longest = self.longest_line(s.doc, s.tab, body.h) + 1;
                let total = longest.max(view.scroll_col + page);
                let columns = Scrolls::Columns(s.pane, s.tab);
                bars.extend(Bar::new(
                    columns,
                    s.horizontal,
                    total,
                    page,
                    view.scroll_col,
                ));
            }
        }
        self.bars.strips = strips;
        let shown: Vec<TabId> = self.bars.strips.iter().map(|s| s.tab).collect();
        self.bars.maps.retain(|t, _| shown.contains(t));

        let last_column = |r: Rect| Rect::new(r.right().saturating_sub(1), r.y, r.w.min(1), r.h);
        for pl in &self.frame.panes {
            if self.content_in(pl.pane) == Some(TabContent::Git) {
                let (g, l) = (&self.git, git_ui::layout(pl.body));
                let lines = g.diff.as_ref().map_or(0, |(_, d)| d.len());
                for (what, r, total, scroll) in [
                    (Scrolls::GitFiles, l.list, g.rows.len(), g.scroll),
                    (Scrolls::GitDiff, l.diff, lines, g.diff_scroll),
                ] {
                    bars.extend(Bar::new(what, last_column(r), total, r.h as usize, scroll));
                }
                continue;
            }
            let list = match self.content_in(pl.pane) {
                Some(TabContent::Tunnels) => {
                    let t = &self.tunnels;
                    Some((Scrolls::Tunnels, t.rows.len(), t.pos.scroll))
                }
                Some(TabContent::Docker) => {
                    let d = &self.docker;
                    Some((Scrolls::Docker, d.rows.len(), d.pos.scroll))
                }
                _ => None,
            };
            if let Some((what, rows, scroll)) = list {
                let r = crate::list::layout(pl.body).list;
                bars.extend(Bar::new(what, last_column(r), rows, r.h as usize, scroll));
                continue;
            }
            if self.content_in(pl.pane) == Some(TabContent::Search) {
                let (s, r) = (&self.search, crate::search_ui::layout(pl.body).list);
                let (what, rows) = (Scrolls::Search, s.rows.len());
                bars.extend(Bar::new(what, last_column(r), rows, r.h as usize, s.scroll));
                continue;
            }
            let tab = self.ws.pane(pl.pane).and_then(|p| p.active_tab());
            let Some((tab, p)) = tab.and_then(|t| Some((t.id, self.previews.get(&t.id)?))) else {
                continue;
            };
            let total = p.rendered().map_or(0, |r| r.lines.len());
            let what = Scrolls::Preview(pl.pane, tab);
            let rect = last_column(pl.body);
            bars.extend(Bar::new(what, rect, total, pl.body.h as usize, p.scroll));
            // Its row was taken from the body if something is wider.
            let b = pl.body;
            if b.bottom() < pl.rect.bottom() {
                let widest = p.rendered().map_or(0, |r| r.width);
                let (what, page) = (Scrolls::PreviewColumns(pl.pane, tab), b.w.saturating_sub(2));
                let rect = Rect::new(b.x, b.bottom(), b.w, 1);
                bars.extend(Bar::new(what, rect, widest, page as usize, p.col));
            }
        }
        // The first row of a dock is its header.
        let list = |dock: Option<Rect>| dock.map(|d| last_column(d.take_top(1).1));
        if let Some(rect) = list(self.frame.left_dock) {
            let e = &self.explorer;
            let (total, page) = (e.rows.len(), rect.h as usize);
            bars.extend(Bar::new(Scrolls::Explorer, rect, total, page, e.scroll));
        }
        if let Some(rect) = list(self.frame.bottom_dock) {
            let (_, total) = self.panel_position();
            let (page, scroll) = (rect.h as usize, self.panel.scroll);
            bars.extend(Bar::new(Scrolls::Panel, rect, total, page, scroll));
        }
        for (i, bar) in bars.iter().enumerate() {
            self.frame.hits.push(bar.rect, 4, HitTarget::Slider(i));
        }
        self.bars.placed = bars;
    }

    fn cached_map(&mut self, s: &Strip, first: usize) -> Map {
        let buf = &self.docs[&s.doc];
        let key = (s.doc, buf.version(), first, s.map.h);
        if let Some((k, map)) = self.bars.maps.get(&s.tab) {
            if *k == key {
                return map.clone();
            }
        }
        let map = draw_map(self, s.doc, buf, first, s.map.h);
        self.bars.maps.insert(s.tab, (key, map.clone()));
        map
    }

    fn set_scroll(&mut self, what: Scrolls, to: usize) {
        match what {
            Scrolls::Lines(_, tab) | Scrolls::Columns(_, tab) => {
                let Some(v) = self.views.get_mut(&tab) else {
                    return;
                };
                v.reveal = false;
                if matches!(what, Scrolls::Lines(..)) {
                    v.scroll_line = to;
                } else {
                    v.scroll_col = to;
                }
            }
            Scrolls::Preview(_, tab) => {
                if let Some(p) = self.previews.get_mut(&tab) {
                    p.scroll = to;
                }
            }
            Scrolls::PreviewColumns(_, tab) => {
                if let Some(p) = self.previews.get_mut(&tab) {
                    p.col = to;
                }
            }
            Scrolls::GitFiles => self.git.scroll = to,
            Scrolls::GitDiff => self.git.diff_scroll = to,
            Scrolls::Search => self.search.scroll = to,
            Scrolls::Tunnels => self.tunnels.pos.scroll = to,
            Scrolls::Docker => self.docker.pos.scroll = to,
            Scrolls::Explorer => self.explorer.scroll = to,
            Scrolls::Panel => {
                self.panel.scroll = to;
                self.panel.reveal = false;
            }
        }
    }

    /// Presses slider `i`: grabs the thumb, or jumps to the place clicked.
    pub(crate) fn press_bar(&mut self, i: usize, col: u16, row: u16) -> Option<BarDrag> {
        let bar = self.bars.placed.get(i)?;
        let cell = bar.cell(col, row);
        let scrolls = bar.scrolls;
        let held = bar.on_thumb(cell);
        let to = match &bar.map {
            // The line clicked goes to the middle.
            Some(m) => (m.first + cell as usize * MAP_LINES).saturating_sub(bar.page / 2),
            None => bar.scroll_at(cell.saturating_sub(bar.len / 2)),
        };
        let to = to.min(bar.max);
        let drag = BarDrag {
            scrolls,
            map: bar.map.is_some(),
            grab: held.then(|| cell - bar.start),
        };
        // A preview follows the editor beside it unless it has the focus.
        if let Some(pane) = scrolls.pane() {
            self.ws.focus(pane);
            self.focus = Focus::Editor;
        }
        if !held {
            self.set_scroll(scrolls, to);
        }
        Some(drag)
    }

    /// Continues a drag; returns it with the grab point settled.
    pub(crate) fn drag_bar(&mut self, mut drag: BarDrag, col: u16, row: u16) -> BarDrag {
        let same = |b: &&Bar| b.scrolls == drag.scrolls && b.map.is_some() == drag.map;
        let Some(bar) = self.bars.placed.iter().find(same) else {
            return drag;
        };
        let cell = bar.cell(col, row);
        let grab = *drag.grab.get_or_insert(
            cell.saturating_sub(bar.start)
                .min(bar.len.saturating_sub(1)),
        );
        let to = bar.scroll_at(cell.saturating_sub(grab));
        self.set_scroll(drag.scrolls, to);
        drag
    }

    /// The wheel turned sideways over `pane`. Returns whether that scrolls.
    pub(crate) fn wheel_sideways(&mut self, pane: PaneId, n: isize) -> bool {
        let wide = |b: &Bar| b.scrolls.sideways() && b.scrolls.pane() == Some(pane);
        let bar = self.bars.placed.iter().position(wide);
        if let Some(i) = bar {
            self.wheel_bar(i, n);
        }
        bar.is_some()
    }

    /// The wheel over slider `i`.
    pub(crate) fn wheel_bar(&mut self, i: usize, n: isize) {
        let Some(bar) = self.bars.placed.get(i) else {
            return;
        };
        let (what, max) = (bar.scrolls, bar.max);
        let now = match what {
            Scrolls::Lines(_, t) => self.views.get(&t).map_or(0, |v| v.scroll_line),
            Scrolls::Columns(_, t) => self.views.get(&t).map_or(0, |v| v.scroll_col),
            Scrolls::Preview(_, t) => self.previews.get(&t).map_or(0, |p| p.scroll),
            Scrolls::PreviewColumns(_, t) => self.previews.get(&t).map_or(0, |p| p.col),
            Scrolls::GitFiles => self.git.scroll,
            Scrolls::GitDiff => self.git.diff_scroll,
            Scrolls::Search => self.search.scroll,
            Scrolls::Tunnels => self.tunnels.pos.scroll,
            Scrolls::Docker => self.docker.pos.scroll,
            Scrolls::Explorer => self.explorer.scroll,
            Scrolls::Panel => self.panel.scroll,
        };
        self.set_scroll(what, now.saturating_add_signed(n).min(max));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: Scrolls = Scrolls::Explorer;

    #[test]
    fn thumbs_reach_both_ends() {
        let rect = Rect::new(5, 2, 1, 20);
        assert_eq!(Bar::new(E, rect, 20, 20, 0), None);
        for total in [21, 30, 100, 5_000, 1_000_000] {
            let at = |scroll| Bar::new(E, rect, total, 20, scroll).unwrap();
            let max = total - 20;
            assert_eq!(at(0).start, 0);
            assert_eq!(at(max).start + at(max).len, 20, "{total}");
            assert_eq!(at(max + 9).start, at(max).start, "past the end");
            assert_eq!(at(0).scroll_at(0), 0);
            assert_eq!(at(0).scroll_at(99), max);
        }
    }

    #[test]
    fn minimap_follows_long_documents() {
        let rect = Rect::new(0, 0, 10, 10);
        let at = |total, scroll| Bar::minimap(E, rect, total, 10, scroll);
        let first = |b: &Bar| b.map.as_ref().unwrap().first;
        // Short: it does not move.
        assert_eq!((first(&at(30, 20)), at(30, 20).start), (0, 5));
        assert_eq!(at(5, 0).len, 2);
        // Long: the ends meet the ends.
        assert_eq!((first(&at(1000, 0)), at(1000, 0).start), (0, 0));
        let end = at(1000, 990);
        assert_eq!((first(&end), end.start), (960, 7));
        assert_eq!(end.scroll_at(end.travel), 990);
    }

    #[test]
    fn braille_dots() {
        let all = (0..2).flat_map(|x| (0..4).map(move |y| dot(x, y)));
        assert_eq!(all.fold(0, |a, b| a | b), 0xff);
        assert_eq!(char::from_u32(0x2800 + u32::from(dot(1, 3))), Some('⢀'));
    }
}
