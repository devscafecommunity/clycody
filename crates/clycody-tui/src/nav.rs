//! Code navigation: language-server questions about the cursor position, the
//! bottom panel that lists places, the hover popup and "go back".

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use clycody_core::{DocId, DocVersion, DocumentBuffer, Selection};
use clycody_layout::{DockSide, HitTarget, Key, Rect, TabId};
use clycody_lsp::{
    Location, LspCommand, Position, PositionEncoding, Reply, Request, RequestKind, col_to_char,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, Focus};
use crate::files::moved;
use crate::input::KeyInput;
use crate::view;

/// Jumps remembered for "go back".
const MAX_HISTORY: usize = 100;
/// Largest hover text area.
const HOVER_COLS: u16 = 80;
const HOVER_ROWS: u16 = 12;

/// What the bottom dock shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Panel {
    /// Diagnostics.
    #[default]
    Problems,
    /// Places found by the last search.
    Places,
    /// Integrated terminals.
    Terminal,
    /// Agent CLIs.
    Agents,
}

/// A row of the places list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// File.
    pub path: PathBuf,
    /// Zero-based line.
    pub line: usize,
    /// Char column.
    pub col: usize,
    /// Text of the line, trimmed.
    pub text: String,
    /// Chars of `text` that matched a search.
    pub mark: Range<usize>,
}

/// Result list of a search.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// Upper-case panel title.
    pub title: &'static str,
    /// Rows.
    pub rows: Vec<Place>,
    /// Selected row.
    pub selected: usize,
}

/// Bottom panel state.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    /// List on screen.
    pub active: Panel,
    /// First visible row.
    pub scroll: usize,
    /// Scroll to the selection on the next frame.
    pub reveal: bool,
    /// Header tabs placed this frame.
    pub tabs: Vec<(Panel, Rect, String)>,
}

/// Hover popup at the cursor.
#[derive(Debug, Clone)]
pub struct Hover {
    text: String,
    /// Wrapped lines, laid out this frame.
    pub lines: Vec<String>,
    /// First visible line.
    pub scroll: usize,
    /// Box drawn this frame, borders included.
    pub rect: Rect,
}

impl Hover {
    fn rows(&self) -> usize {
        self.rect.h.saturating_sub(2) as usize
    }

    /// Scrolls by `delta` lines.
    pub(crate) fn scroll_by(&mut self, delta: isize) {
        let max = self.lines.len().saturating_sub(self.rows());
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
    }

    /// Wraps the text and places the box next to the `cursor` cell: below it
    /// if there is room, else on the roomier side.
    fn place(&mut self, cursor: (u16, u16), area: Rect) {
        let (x, y) = cursor;
        let max_w = HOVER_COLS.min(area.w.saturating_sub(4)).max(1);
        self.lines = wrap(&self.text, max_w as usize);
        let w = self.lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16 + 4;
        let below = area.bottom().saturating_sub(y + 1);
        let above = y.saturating_sub(area.y);
        let want = (self.lines.len() as u16).min(HOVER_ROWS) + 2;
        let use_below = below >= want || below >= above;
        let h = want.min(if use_below { below } else { above });
        self.rect = Rect::new(
            x.min(area.right().saturating_sub(w)).max(area.x),
            if use_below { y + 1 } else { y - h },
            w.min(area.w),
            h,
        );
        self.scroll_by(0);
    }
}

/// A question waiting for its answer, and where it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    id: u64,
    kind: RequestKind,
    origin: Origin,
}

/// The answer only matters while this has not changed.
type Origin = (TabId, usize, DocVersion);

/// Navigation state private to this module.
#[derive(Debug, Default)]
pub(crate) struct Nav {
    pub(crate) asked: Option<Asked>,
    last_id: u64,
    history: Vec<(PathBuf, usize, usize)>,
}

/// `(line, char column, char index)` of a server position, clamped to `buf`.
pub(crate) fn resolve(
    buf: &DocumentBuffer,
    p: Position,
    enc: PositionEncoding,
) -> (usize, usize, usize) {
    let line = (p.line as usize).min(buf.len_lines() - 1);
    let col = col_to_char(&buf.line_text(line), p.character, enc);
    (line, col, buf.line_to_char(line) + col)
}

impl App {
    // ----- questions ------------------------------------------------------

    fn origin(&self) -> Option<Origin> {
        let (_, tab, doc) = self.active_editor()?;
        let head = self.views.get(&tab)?.sel.head;
        Some((tab, head, self.docs.get(&doc)?.version()))
    }

    /// Asks the language server about the cursor position.
    pub(crate) fn ask(&mut self, kind: RequestKind) {
        let (Some(origin), Some((_, _, doc))) = (self.origin(), self.active_editor()) else {
            return;
        };
        if self.language_id(doc).is_none() {
            self.info("No language server for this file");
            return;
        }
        self.nav.last_id += 1;
        let id = self.nav.last_id;
        self.nav.asked = Some(Asked { id, kind, origin });
        // Answers must match the text on screen.
        self.flush_change(doc);
        self.lsp_request(doc, |path, buf| {
            let (line, col) = buf.char_to_line_col(origin.1);
            LspCommand::Request(Request {
                id,
                kind,
                path,
                line,
                col,
                line_text: buf.line_text(line),
            })
        });
    }

    /// Handles the answer to [`ask`](Self::ask), unless it is outdated.
    pub(crate) fn answered(&mut self, id: u64, result: Result<Reply, String>) {
        let Some(asked) = self.nav.asked.take_if(|a| a.id == id) else {
            return;
        };
        if self.focus != Focus::Editor || self.origin() != Some(asked.origin) {
            return;
        }
        // An earlier "try again" no longer applies.
        self.status = None;
        match result {
            Err(e) => self.warn(e),
            Ok(Reply::Hover(Some(text))) => {
                self.hover = Some(Hover {
                    text,
                    lines: Vec::new(),
                    scroll: 0,
                    rect: Rect::default(),
                });
            }
            Ok(Reply::Hover(None)) => self.info("Nothing to show here"),
            Ok(Reply::Locations {
                locations,
                encoding,
            }) => self.found(asked.kind, &locations, encoding),
            Ok(Reply::Completion { .. }) => {}
        }
    }

    fn found(&mut self, kind: RequestKind, found: &[Location], enc: PositionEncoding) {
        let definition = kind == RequestKind::Definition;
        match found {
            [] if definition => self.info("No definition found"),
            [] => self.info("No references found"),
            [only] if definition => {
                let start = only.range.start;
                self.jump(&only.path, |buf| {
                    Selection::point(resolve(buf, start, enc).2)
                });
            }
            many => {
                let title = if definition {
                    "DEFINITIONS"
                } else {
                    "REFERENCES"
                };
                self.places = Places {
                    title,
                    rows: self.place_rows(many, enc),
                    selected: 0,
                };
                self.show_panel(Panel::Places);
            }
        }
    }

    fn place_rows(&self, found: &[Location], enc: PositionEncoding) -> Vec<Place> {
        let mut open: HashMap<&Path, Option<DocId>> = HashMap::new();
        found
            .iter()
            .map(|l| {
                let doc = *open
                    .entry(&l.path)
                    .or_insert_with(|| self.doc_by_path(&l.path));
                let line = l.range.start.line as usize;
                // An open buffer may differ from the disk.
                let text = doc
                    .and_then(|d| self.docs.get(&d))
                    .filter(|b| line < b.len_lines())
                    .map(|b| b.line_text(line))
                    .or_else(|| l.preview.clone())
                    .unwrap_or_default();
                Place {
                    path: l.path.clone(),
                    line,
                    col: col_to_char(&text, l.range.start.character, enc),
                    text: text.trim().to_string(),
                    mark: 0..0,
                }
            })
            .collect()
    }

    // ----- jumps ----------------------------------------------------------

    fn current_place(&self) -> Option<(PathBuf, usize, usize)> {
        let (_, tab, doc) = self.active_editor()?;
        let buf = self.docs.get(&doc)?;
        let (line, col) = buf.char_to_line_col(self.views.get(&tab)?.sel.head);
        Some((buf.path()?.to_path_buf(), line, col))
    }

    /// Opens `path` with the selection given by `target`, remembering where
    /// the cursor was.
    fn jump(&mut self, path: &Path, target: impl FnOnce(&DocumentBuffer) -> Selection) {
        let from = self.current_place();
        if !self.open_at(path, target) || from == self.current_place() {
            return;
        }
        if self.nav.history.len() == MAX_HISTORY {
            self.nav.history.remove(0);
        }
        self.nav.history.extend(from);
    }

    fn open_at(&mut self, path: &Path, target: impl FnOnce(&DocumentBuffer) -> Selection) -> bool {
        let tab = match self.open_path(path) {
            Ok(tab) => tab,
            Err(e) => {
                self.warn(e);
                return false;
            }
        };
        if let Some(buf) = self.doc_of(tab).and_then(|d| self.docs.get(&d)) {
            let sel = target(buf);
            self.set_selection(tab, sel);
        }
        true
    }

    /// Follows a renamed file or folder.
    pub(crate) fn nav_moved(&mut self, old: &Path, new: &Path) {
        let history = self.nav.history.iter_mut().map(|h| &mut h.0);
        let places = self.places.rows.iter_mut().map(|p| &mut p.path);
        for path in history.chain(places) {
            if let Some(to) = moved(path, old, new) {
                *path = to;
            }
        }
    }

    /// Returns to where the last jump started.
    pub(crate) fn go_back(&mut self) {
        match self.nav.history.pop() {
            Some((path, line, col)) => {
                self.open_at(&path, |buf| {
                    Selection::point(buf.line_col_to_char(line, col))
                });
            }
            None => self.info("No previous location"),
        }
    }

    // ----- bottom panel ---------------------------------------------------

    /// Shows a list in the bottom dock and focuses it.
    pub(crate) fn show_panel(&mut self, panel: Panel) {
        if panel == Panel::Places && self.places.rows.is_empty() {
            self.info("No search results yet");
            return;
        }
        self.panel.active = panel;
        self.panel.scroll = 0;
        self.panel.reveal = true;
        self.ws.bottom.open = true;
        self.focus = Focus::Panel;
    }

    /// `(selected row, rows)` of the list on screen.
    pub(crate) fn panel_position(&self) -> (usize, usize) {
        match self.panel.active {
            Panel::Problems => (self.problem_selected, self.problems().len()),
            Panel::Places => (self.places.selected, self.places.rows.len()),
            Panel::Terminal | Panel::Agents => (0, 0),
        }
    }

    fn select_panel_row(&mut self, row: usize) {
        match self.panel.active {
            Panel::Problems => self.problem_selected = row,
            Panel::Places => self.places.selected = row,
            Panel::Terminal | Panel::Agents => {}
        }
        self.panel.reveal = true;
    }

    /// Opens row `row` of the list on screen.
    pub(crate) fn open_panel_row(&mut self, row: usize) {
        match self.panel.active {
            Panel::Problems => self.open_problem(row),
            Panel::Places => {
                let Some(place) = self.places.rows.get(row).cloned() else {
                    return;
                };
                self.places.selected = row;
                self.jump(&place.path, |buf| {
                    let anchor = buf.line_col_to_char(place.line, place.col);
                    let end = place.col + place.mark.len();
                    let head = buf.line_col_to_char(place.line, end);
                    Selection::new(anchor, head)
                });
            }
            Panel::Terminal | Panel::Agents => {}
        }
    }

    pub(crate) fn panel_key(&mut self, key: KeyInput) {
        let (selected, len) = self.panel_position();
        let last = len.saturating_sub(1);
        let page = self.panel_height().max(1);
        let row = match key.chord.key {
            Key::Up => selected.saturating_sub(1),
            Key::Down => selected + 1,
            Key::PageUp => selected.saturating_sub(page),
            Key::PageDown => selected + page,
            Key::Home => 0,
            Key::End => last,
            Key::Enter => return self.open_panel_row(selected),
            Key::Esc => return self.focus = Focus::Editor,
            _ => return,
        };
        self.select_panel_row(row.min(last));
    }

    /// Rows available below the panel header.
    fn panel_height(&self) -> usize {
        self.frame
            .bottom_dock
            .map_or(0, |d| d.h.saturating_sub(1) as usize)
    }

    pub(crate) fn scroll_panel(&mut self, delta: isize) {
        self.panel.scroll = self.panel.scroll.saturating_add_signed(delta);
        self.panel.reveal = false;
    }

    /// Places the header tabs and clamps the scroll position.
    pub(crate) fn prepare_panel(&mut self) {
        self.panel.tabs.clear();
        let Some(dock) = self.frame.bottom_dock else {
            return;
        };
        let (errors, warnings) = self.problem_totals();
        let mut labels = vec![(
            Panel::Problems,
            format!("PROBLEMS  ✖ {errors}  ⚠ {warnings}"),
        )];
        if !self.places.rows.is_empty() {
            let label = format!("{} {}", self.places.title, self.places.rows.len());
            labels.push((Panel::Places, label));
        }
        labels.push((Panel::Terminal, "TERMINAL".into()));
        labels.push((Panel::Agents, "AGENTS".into()));
        let mut x = dock.x + 1;
        for (i, (panel, label)) in labels.into_iter().enumerate() {
            let w = (label.width() as u16).min(dock.right().saturating_sub(x));
            let rect = Rect::new(x, dock.y, w, 1);
            let target = HitTarget::DockTab(DockSide::Bottom, i);
            self.frame.hits.push(rect, 1, target);
            self.panel.tabs.push((panel, rect, label));
            x += w + 3;
        }

        let rows = self.panel_height();
        let (selected, len) = self.panel_position();
        let p = &mut self.panel;
        if std::mem::take(&mut p.reveal) {
            p.scroll = p
                .scroll
                .clamp((selected + 1).saturating_sub(rows), selected);
        }
        p.scroll = p.scroll.min(len.saturating_sub(rows));
    }

    // ----- hover ----------------------------------------------------------

    /// Lets an open hover popup react to a key. Returns true if it used it.
    pub(crate) fn hover_key(&mut self, key: KeyInput) -> bool {
        let Some(hover) = self.hover.as_mut() else {
            return false;
        };
        let page = hover.rows().max(1) as isize;
        match key.chord.key {
            Key::PageUp => hover.scroll_by(-page),
            Key::PageDown => hover.scroll_by(page),
            Key::Esc => self.hover = None,
            _ => {
                self.hover = None;
                return false;
            }
        }
        true
    }

    /// Places the popup, or drops it when the cursor is not on screen.
    pub(crate) fn prepare_hover(&mut self, area: Rect) {
        let Some(mut hover) = self.hover.take() else {
            return;
        };
        let Some(cursor) = view::cursor_position(self) else {
            return;
        };
        hover.place(cursor, area);
        self.frame.hits.push(hover.rect, 10, HitTarget::Overlay);
        self.hover = Some(hover);
    }
}

/// Wraps `text` to `width` columns, at spaces when possible.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end().replace('\t', "    ");
        let mut rest = line.as_str();
        if rest.is_empty() {
            out.push(String::new());
        }
        while rest.width() > width {
            let cut = cut_at(rest, width);
            out.push(rest[..cut].trim_end().to_string());
            rest = rest[cut..].trim_start();
        }
        if !rest.is_empty() {
            out.push(rest.to_string());
        }
    }
    out
}

/// Byte index where a too-long line breaks: after the last space that fits
/// (indentation aside), else after the last char that fits.
fn cut_at(line: &str, width: usize) -> usize {
    let indent = line.len() - line.trim_start().len();
    let mut used = 0;
    let mut space = None;
    for (i, c) in line.char_indices() {
        used += c.width().unwrap_or(0);
        if used > width {
            // Always advance, even if one char is wider than the box.
            return space.unwrap_or(i.max(c.len_utf8()));
        }
        if c == ' ' && i >= indent {
            space = Some(i + 1);
        }
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap("a\n\nb", 5), ["a", "", "b"]);
        assert_eq!(wrap("    ab cd", 7), ["    ab", "cd"]);
        assert_eq!(wrap("世界", 1), ["世", "界"], "always makes progress");
        assert_eq!(wrap("世界", 3), ["世", "界"]);
    }

    #[test]
    fn hover_prefers_below_then_the_roomier_side() {
        let area = Rect::new(0, 0, 40, 20);
        let place = |cursor| {
            let mut h = Hover {
                text: "x\n".repeat(30),
                lines: Vec::new(),
                scroll: 99,
                rect: Rect::default(),
            };
            h.place(cursor, area);
            assert_eq!(h.scroll, h.lines.len() - h.rows(), "scroll is clamped");
            (h.rect.x, h.rect.y, h.rect.h)
        };
        assert_eq!(place((3, 2)), (3, 3, 14));
        assert_eq!(place((39, 18)), (35, 4, 14));
        assert_eq!(place((0, 9)), (0, 10, 10));
    }
}
