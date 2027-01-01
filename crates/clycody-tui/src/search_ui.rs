//! The Search tab: what to find, in which files, and the matches by file.
//!
//! Typing searches after a short pause. The app queues a [`SearchRequest`];
//! the UI loop runs it and hands the batches to [`App::search_batch`].

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clycody_layout::{Key, PaneId, Rect, TabContent};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::files::moved;
use crate::find::Options;
use crate::input::KeyInput;
use crate::nav::Place;
use crate::prompt::LineInput;
use crate::search::{MAX_HITS, SearchBatch, SearchRequest, file_filter};

/// Pause in typing before the search starts.
const DELAY: Duration = Duration::from_millis(200);
/// Columns of the labels before the fields.
const LABELS: u16 = 9;
/// Rows from which there is space between the fields.
const ROOMY: u16 = 12;
/// Widest field.
const FIELD: u16 = 70;

/// Where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Area {
    /// Text to find.
    #[default]
    Query,
    /// Files to look in.
    Files,
    /// The matches.
    Results,
}

/// The matches in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// File.
    pub path: PathBuf,
    /// Matches, in order.
    pub hits: Vec<Place>,
    /// Its matches are listed.
    pub open: bool,
}

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A file, by index in the groups.
    File(usize),
    /// A match: group and index in it.
    Hit(usize, usize),
}

impl Row {
    fn group(self) -> usize {
        match self {
            Row::File(g) | Row::Hit(g, _) => g,
        }
    }
}

/// State of the Search tab. It survives closing the tab.
#[derive(Debug, Default)]
pub struct SearchState {
    /// Text to find.
    pub query: LineInput,
    /// Files to look in: names and folders, `!` before those to leave out.
    pub files: LineInput,
    /// Where the keys go.
    pub area: Area,
    /// Matches by file.
    pub groups: Vec<Group>,
    /// Rows of the list.
    pub rows: Vec<Row>,
    /// Selected row.
    pub selected: usize,
    /// First row on screen.
    pub scroll: usize,
    reveal: bool,
    /// A search is running.
    pub running: bool,
    /// Why there is no search.
    pub error: Option<String>,
    /// When to search for what was typed.
    due: Option<Instant>,
    /// The search running or done last.
    id: u64,
    /// The one `groups` are from.
    shown: u64,
}

/// Areas of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLayout {
    /// Field for the text.
    pub query: Rect,
    /// Field for the files.
    pub files: Rect,
    /// Number of matches, or what is wrong.
    pub summary: Rect,
    /// Matches.
    pub list: Rect,
}

/// Divides a tab's body.
pub fn layout(body: Rect) -> SearchLayout {
    // With room to spare, blank rows keep the fields apart.
    let gap = u16::from(body.h >= ROOMY);
    let row = |area: Rect, gap: u16| {
        let (row, rest) = area.take_top(area.h.min(1));
        (row, rest.take_top(gap).1)
    };
    let (query, rest) = row(body, gap);
    let (files, rest) = row(rest, gap);
    let (summary, list) = row(rest, 0);
    let toggles: u16 = TOGGLES.iter().map(|(l, _)| l.width() as u16).sum();
    let field = |row: Rect| {
        let (_, row) = row.take_left(LABELS);
        row.take_left(row.w.saturating_sub(toggles + 2).min(FIELD))
            .0
    };
    SearchLayout {
        query: field(query),
        files: field(files),
        summary,
        list,
    }
}

/// Reaches one option.
type Flag = fn(&mut Options) -> &mut bool;

/// Buttons beside the text, left to right.
const TOGGLES: [(&str, Flag); 3] = [
    (" Aa ", |o| &mut o.case),
    (" W ", |o| &mut o.word),
    (" .* ", |o| &mut o.regex),
];

/// The option buttons, with their places and whether they are on.
pub fn toggles(l: SearchLayout, mut options: Options) -> Vec<(Rect, &'static str, bool)> {
    let mut x = l.query.right() + 1;
    let place = |(label, flag): &(&'static str, Flag)| {
        let rect = Rect::new(x, l.query.y, label.width() as u16, l.query.h);
        x = rect.right();
        (rect, *label, *flag(&mut options))
    };
    let all: Vec<_> = TOGGLES.iter().map(place).collect();
    if l.query.is_empty() { Vec::new() } else { all }
}

impl SearchState {
    fn field(&mut self) -> Option<&mut LineInput> {
        match self.area {
            Area::Query => Some(&mut self.query),
            Area::Files => Some(&mut self.files),
            Area::Results => None,
        }
    }

    fn clear(&mut self) {
        self.groups.clear();
        self.rows.clear();
        self.selected = 0;
        self.scroll = 0;
    }

    fn list(&mut self) {
        let rows = self.groups.iter().enumerate().flat_map(|(g, group)| {
            let hits = if group.open { group.hits.len() } else { 0 };
            std::iter::once(Row::File(g)).chain((0..hits).map(move |h| Row::Hit(g, h)))
        });
        self.rows = rows.collect();
    }

    /// Number of matches.
    pub fn total(&self) -> usize {
        self.groups.iter().map(|g| g.hits.len()).sum()
    }

    /// The line above the list, and whether it is an error.
    pub fn summary(&self) -> (String, bool) {
        if let Some(e) = &self.error {
            return (e.clone(), true);
        }
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let (hits, files) = (self.total(), self.groups.len());
        let found = format!("{hits} result{} in {files} file{}", s(hits), s(files));
        let text = match hits {
            _ if self.query.text().is_empty() => String::new(),
            0 if self.running || self.due.is_some() => "Searching…".into(),
            0 => "No results".into(),
            _ if self.running => format!("{found}…"),
            MAX_HITS.. => format!("First {found}"),
            _ => found,
        };
        (text, false)
    }

    fn select(&mut self, row: usize) {
        self.selected = row.min(self.rows.len().saturating_sub(1));
        self.reveal = true;
    }

    /// Shows or hides the matches of the selected file.
    fn fold(&mut self, open: bool) {
        let Some(g) = self.rows.get(self.selected).map(|r| r.group()) else {
            return;
        };
        self.groups[g].open = open;
        self.list();
        let file = self.rows.iter().position(|r| *r == Row::File(g));
        self.select(file.unwrap_or(0));
    }

    fn toggle(&mut self, g: usize) {
        self.fold(!self.groups[g].open);
    }

    /// Follows a renamed file or folder.
    pub(crate) fn moved(&mut self, old: &Path, new: &Path) {
        for g in &mut self.groups {
            if let Some(to) = moved(&g.path, old, new) {
                g.hits.iter_mut().for_each(|h| h.path.clone_from(&to));
                g.path = to;
            }
        }
    }
}

impl App {
    /// Whether the keyboard is in the Search tab.
    pub(crate) fn search_has_keys(&self) -> bool {
        self.focus == Focus::Editor
            && self.content_in(self.ws.focused()) == Some(TabContent::Search)
    }

    /// Opens the Search tab with the cursor in the text to find. Text
    /// selected on one line is searched for at once.
    pub(crate) fn open_search(&mut self) {
        let selected = self.selected_text().map(|(_, _, _, text)| text);
        let selected = selected.filter(|t| !t.is_empty() && !t.contains('\n'));
        self.remember_tab();
        let open = self
            .ws
            .tabs()
            .find(|(_, t)| t.content == TabContent::Search);
        match open.map(|(p, t)| (p, t.id)) {
            Some((pane, tab)) => {
                self.ws.activate(pane, tab);
            }
            None => {
                self.ws.open(self.document_pane(), TabContent::Search);
            }
        }
        self.focus = Focus::Editor;
        self.search.area = Area::Query;
        if let Some(text) = selected {
            self.search.query = LineInput::new(text.clone(), text.len());
            self.start_search();
        }
    }

    // ----- searching ------------------------------------------------------

    /// When a search for what was typed is due.
    pub(crate) fn search_deadline(&self) -> Option<Instant> {
        self.search.due
    }

    /// Starts the search that is due. Returns whether one was.
    pub(crate) fn search_tick(&mut self, now: Instant) -> bool {
        let due = self.search.due.is_some_and(|t| t <= now);
        if due {
            self.start_search();
        }
        due
    }

    /// Queues a search for what the fields say. The old results stay until
    /// the first new ones arrive.
    pub(crate) fn start_search(&mut self) {
        let s = &mut self.search;
        s.due = None;
        // Whatever is still running is out of date.
        s.id += 1;
        s.running = false;
        let regex = self.find.options.compile(s.query.text());
        let filter = file_filter(&self.root, s.files.text());
        let (regex, files) = match (regex, filter) {
            (Ok(Some(regex)), Ok(files)) => (regex, files),
            (Ok(None), _) => {
                s.error = None;
                return s.clear();
            }
            (Err(e), _) | (_, Err(e)) => {
                s.error = Some(e);
                return s.clear();
            }
        };
        s.error = None;
        s.running = true;
        let unsaved = self.docs.values().filter(|b| b.is_dirty());
        let unsaved = unsaved.filter_map(|b| Some((b.path()?.to_path_buf(), b.text())));
        self.search_out = Some(SearchRequest {
            id: self.search.id,
            root: self.root.clone(),
            regex,
            files,
            unsaved: unsaved.collect(),
            hide_ignored: self.settings().files.hide_ignored,
        });
    }

    /// Adds results of the running search.
    pub fn search_batch(&mut self, batch: SearchBatch) {
        let s = &mut self.search;
        if batch.id != s.id || !s.running {
            return;
        }
        if s.shown != batch.id {
            s.shown = batch.id;
            s.clear();
        }
        s.running = !batch.done;
        for hit in batch.hits {
            match s.groups.last_mut().filter(|g| g.path == hit.path) {
                Some(g) => g.hits.push(hit),
                None => s.groups.push(Group {
                    path: hit.path.clone(),
                    hits: vec![hit],
                    open: true,
                }),
            }
        }
        s.list();
    }

    fn open_search_row(&mut self, row: usize) {
        match self.search.rows.get(row).copied() {
            Some(Row::File(g)) => self.search.toggle(g),
            Some(Row::Hit(g, h)) => {
                let hit = self.search.groups[g].hits[h].clone();
                self.jump_to_place(&hit);
            }
            None => {}
        }
    }

    // ----- input ----------------------------------------------------------

    /// A key in the Search tab. Returns false to let a shortcut run.
    pub(crate) fn search_key(&mut self, key: KeyInput) -> bool {
        let m = key.chord.mods;
        if self.find.options.toggle(key) {
            self.start_search();
            return true;
        }
        if key.chord.key == Key::Char('v') && m.ctrl && !m.alt && !m.shift {
            let text = self.clipboard.clone();
            self.search_paste(&text);
            return true;
        }
        // Chords with Alt move between groups; Ctrl moves by words.
        if m.alt || (m.ctrl && !matches!(key.chord.key, Key::Left | Key::Right | Key::Backspace)) {
            return false;
        }
        match key.chord.key {
            Key::Tab | Key::BackTab => {
                let order = [Area::Query, Area::Files, Area::Results];
                let at = order.iter().position(|a| *a == self.search.area);
                let back = m.shift || key.chord.key == Key::BackTab;
                let step = if back { 2 } else { 1 };
                self.search.area = order[(at.unwrap_or(0) + step) % 3];
                true
            }
            _ if self.search.area == Area::Results => self.search_list_key(key),
            _ => self.search_field_key(key),
        }
    }

    fn search_field_key(&mut self, key: KeyInput) -> bool {
        let s = &mut self.search;
        match key.chord.key {
            Key::Esc => self.leave_tool(),
            Key::Up => s.area = Area::Query,
            Key::Down => s.area = Area::Results,
            // Again even if nothing changed: the files may have.
            Key::Enter => {
                s.area = Area::Results;
                self.start_search();
            }
            _ => {
                let Some(field) = s.field() else { return false };
                let before = field.text().to_string();
                if !field.key(key) {
                    return false;
                }
                if field.text() != before {
                    s.due = Some(Instant::now() + DELAY);
                }
            }
        }
        true
    }

    fn search_list_key(&mut self, key: KeyInput) -> bool {
        let pane = self.ws.focused();
        let page = (layout(self.body_of(pane)).list.h as usize).max(1);
        let s = &mut self.search;
        let at = s.selected;
        match key.chord.key {
            Key::Esc => s.area = Area::Query,
            Key::Up if at == 0 => s.area = Area::Query,
            Key::Up => s.select(at - 1),
            Key::Down => s.select(at + 1),
            Key::PageUp => s.select(at.saturating_sub(page)),
            Key::PageDown => s.select(at + page),
            Key::Home => s.select(0),
            Key::End => s.select(usize::MAX),
            Key::Left => s.fold(false),
            Key::Right if matches!(s.rows.get(at), Some(Row::File(_))) => s.fold(true),
            Key::Right => {}
            Key::Enter => self.open_search_row(at),
            // Typing goes on with the text to find.
            _ if key.text.is_some() || key.chord.key == Key::Backspace => {
                s.area = Area::Query;
                return self.search_field_key(key);
            }
            _ => return false,
        }
        true
    }

    /// Pastes into the field with the cursor.
    pub(crate) fn search_paste(&mut self, text: &str) {
        let s = &mut self.search;
        if s.area == Area::Results {
            s.area = Area::Query;
        }
        if let Some(field) = s.field() {
            field.insert(text);
            s.due = Some(Instant::now() + DELAY);
        }
    }

    /// A left click in the tab in `pane`.
    pub(crate) fn search_click(&mut self, pane: PaneId, col: u16, row: u16) {
        let l = layout(self.body_of(pane));
        let toggles = toggles(l, self.find.options);
        if let Some(i) = toggles.iter().position(|t| t.0.contains(col, row)) {
            let flag = TOGGLES[i].1(&mut self.find.options);
            *flag = !*flag;
            return self.start_search();
        }
        for (area, rect) in [(Area::Query, l.query), (Area::Files, l.files)] {
            if rect.contains(col, row) {
                self.search.area = area;
            }
        }
        if !l.list.contains(col, row) {
            return;
        }
        let i = self.search.scroll + (row - l.list.y) as usize;
        if i < self.search.rows.len() {
            self.search.area = Area::Results;
            self.search.select(i);
            self.open_search_row(i);
        }
    }

    /// The wheel over the tab.
    pub(crate) fn search_wheel(&mut self, n: isize) {
        self.search.scroll = self.search.scroll.saturating_add_signed(n);
    }

    /// Clamps the scroll position.
    pub(crate) fn prepare_search(&mut self) {
        let mut panes = self.ws.panes();
        let shows = |t: &clycody_layout::Tab| t.content == TabContent::Search;
        let pane = panes.find(|p| p.active_tab().is_some_and(shows));
        let Some(pane) = pane.map(|p| p.id) else {
            return;
        };
        let page = layout(self.body_of(pane)).list.h as usize;
        let s = &mut self.search;
        if std::mem::take(&mut s.reveal) {
            let top = (s.selected + 1).saturating_sub(page);
            s.scroll = s.scroll.clamp(top.min(s.selected), s.selected);
        }
        s.scroll = s.scroll.min(s.rows.len().saturating_sub(page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_fit_any_size() {
        for w in [0, 5, 12, 30, 200] {
            for h in [0, 1, 2, 3, 40] {
                let body = Rect::new(3, 2, w, h);
                let l = layout(body);
                let toggles = toggles(l, Options::default());
                let rects = [l.query, l.files, l.summary, l.list];
                for r in rects.into_iter().chain(toggles.iter().map(|t| t.0)) {
                    assert!(r.right() <= body.right() && r.bottom() <= body.bottom());
                }
            }
        }
    }
}
