//! Completion popup: asking the language server, filtering the suggestions
//! as the word grows, and inserting the chosen one.

use clycody_core::ops::Change;
use clycody_core::{CharRange, DocId, DocumentBuffer, Edit, Selection};
use clycody_layout::{HitTarget, Key, Rect, TabId, palette::fuzzy};
use clycody_lsp::{CompletionItem, LspCommand, PositionEncoding, Request, RequestKind, server_key};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::nav::resolve;
use crate::view;
use crate::words::MIN_TYPED;

/// Most rows shown at once.
pub const COMPLETION_ROWS: usize = 10;
/// Popup width bounds, borders excluded.
const MIN_WIDTH: usize = 24;
const MAX_WIDTH: usize = 70;

/// Open completion session.
#[derive(Debug, Clone)]
pub struct Completion {
    id: u64,
    tab: TabId,
    doc: DocId,
    /// Char index where the word being completed starts.
    pub start: usize,
    items: Vec<CompletionItem>,
    encoding: PositionEncoding,
    /// Ask again as the word grows.
    incomplete: bool,
    /// Opened with Ctrl+Space (report an empty answer).
    manual: bool,
    /// From the open files, not from a server.
    words: bool,
    /// A row was chosen with the arrows.
    picked: bool,
    /// Indices into `items` that match, best first, with matched char positions.
    pub shown: Vec<(usize, Vec<usize>)>,
    /// Selected row of `shown`.
    pub selected: usize,
    /// First visible row.
    pub scroll: usize,
    /// Box drawn this frame, borders included.
    pub rect: Rect,
}

impl Completion {
    /// Item of row `row` of `shown`.
    pub fn item(&self, row: usize) -> Option<&CompletionItem> {
        self.shown.get(row).map(|(i, _)| &self.items[*i])
    }

    fn visible(&self) -> usize {
        self.rect.h.saturating_sub(2) as usize
    }

    fn select(&mut self, row: usize) {
        self.selected = row.min(self.shown.len().saturating_sub(1));
        let rows = self.visible().max(1);
        self.scroll = self
            .scroll
            .clamp((self.selected + 1).saturating_sub(rows), self.selected);
    }

    /// Re-ranks the items against `typed` (the text from `start` to the cursor).
    fn filter(&mut self, typed: &str) {
        let mut ranked: Vec<(i32, usize, Vec<usize>)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let (score, _) = fuzzy(typed, &item.filter_text)?;
                // Highlight against the label, which is what is shown.
                let positions = fuzzy(typed, &item.label)
                    .map(|(_, p)| p)
                    .unwrap_or_default();
                Some((score, i, positions))
            })
            .collect();
        let items = &self.items;
        // Names of a database that start like this go before keywords.
        let (words, start) = (self.words, typed.to_lowercase());
        let first =
            |i: &CompletionItem| words && i.preselect && i.label.to_lowercase().starts_with(&start);
        ranked.sort_by(|a, b| {
            let (x, y) = (&items[a.1], &items[b.1]);
            first(y)
                .cmp(&first(x))
                .then(b.0.cmp(&a.0))
                .then(y.preselect.cmp(&x.preselect))
                .then_with(|| x.sort_text.cmp(&y.sort_text))
                .then_with(|| x.label.cmp(&y.label))
        });
        self.shown = ranked.into_iter().map(|(_, i, p)| (i, p)).collect();
        self.selected = 0;
        self.scroll = 0;
    }

    /// Sizes and places the box: below the word if it fits, else above.
    fn place(&mut self, word: (u16, u16), area: Rect) {
        let (x, y) = word;
        let rows = self.shown.len().min(COMPLETION_ROWS) as u16;
        let width = self
            .shown
            .iter()
            .take(200)
            .map(|(i, _)| row_width(&self.items[*i]))
            .max()
            .unwrap_or(0)
            .clamp(MIN_WIDTH, MAX_WIDTH) as u16
            + 2;
        let below = area.bottom().saturating_sub(y + 1);
        let above = y.saturating_sub(area.y);
        let want = rows + 2;
        let use_below = below >= want || below >= above;
        let h = want.min(if use_below { below } else { above });
        let w = width.min(area.w);
        // Align the label column with the word.
        let left = x.saturating_sub(TAG_WIDTH as u16 + 1);
        self.rect = Rect::new(
            left.min(area.right().saturating_sub(w)).max(area.x),
            if use_below { y + 1 } else { y - h },
            w,
            h,
        );
        let selected = self.selected;
        self.select(selected);
    }
}

/// Columns of the kind tag plus its gap.
pub const TAG_WIDTH: usize = 5;

fn row_width(item: &CompletionItem) -> usize {
    let detail = item.detail.as_deref().map_or(0, |d| d.width().min(40) + 2);
    TAG_WIDTH + item.label.width() + detail + 2
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Start of the word that ends at `pos`.
fn word_start(buf: &DocumentBuffer, pos: usize) -> usize {
    let line_start = buf.line_to_char(buf.char_to_line_col(pos).0);
    let mut start = pos;
    while start > line_start
        && buf
            .slice(CharRange::new(start - 1, start))
            .chars()
            .all(is_word)
    {
        start -= 1;
    }
    start
}

impl App {
    fn cursor(&self) -> Option<(TabId, DocId, Selection)> {
        let (_, tab, doc) = self.active_editor()?;
        Some((tab, doc, self.views.get(&tab)?.sel))
    }

    /// Asks for suggestions at the cursor. `trigger` is the server trigger
    /// character just typed, if any.
    pub(crate) fn complete(&mut self, manual: bool, trigger: Option<char>) {
        let Some((tab, doc, sel)) = self.cursor() else {
            return;
        };
        if self.completion_triggers(doc).is_none() {
            return self.complete_words(manual);
        }
        let start = word_start(&self.docs[&doc], sel.head);
        self.completion_seq += 1;
        let id = self.completion_seq;
        // Keep the old list on screen while a refresh is on its way.
        let kept = self
            .completion
            .take()
            .filter(|c| c.tab == tab && c.start == start);
        self.completion = Some(Completion {
            id,
            tab,
            doc,
            start,
            items: kept.as_ref().map(|c| c.items.clone()).unwrap_or_default(),
            encoding: kept
                .as_ref()
                .map_or(PositionEncoding::Utf16, |c| c.encoding),
            incomplete: false,
            manual,
            words: false,
            picked: false,
            shown: kept.map(|c| c.shown).unwrap_or_default(),
            selected: 0,
            scroll: 0,
            rect: Rect::default(),
        });
        self.flush_change(doc);
        let head = sel.head;
        self.lsp_request(doc, |path, buf| {
            let (line, col) = buf.char_to_line_col(head);
            LspCommand::Request(Request {
                id,
                kind: RequestKind::Completion { trigger },
                path,
                line,
                col,
                line_text: buf.line_text(line),
            })
        });
    }

    /// Suggests words of the open files, for lack of a server that completes.
    fn complete_words(&mut self, manual: bool) {
        let Some((tab, doc, sel)) = self.cursor() else {
            return;
        };
        let start = word_start(&self.docs[&doc], sel.head);
        self.completion = Some(Completion {
            id: 0,
            tab,
            doc,
            start,
            items: self.word_items(doc, start),
            encoding: PositionEncoding::Utf16,
            incomplete: false,
            manual,
            words: true,
            picked: false,
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            rect: Rect::default(),
        });
        self.refilter();
        let empty = self.completion.as_ref().is_none_or(|c| c.shown.is_empty());
        if empty {
            self.completion = None;
            if manual {
                self.info("No suggestions");
            }
        }
    }

    /// Whether `id` belongs to the open completion session.
    pub(crate) fn is_completion_reply(&self, id: u64) -> bool {
        self.completion.as_ref().is_some_and(|c| c.id == id)
    }

    /// Handles the server's suggestions.
    pub(crate) fn completed(
        &mut self,
        result: Result<(Vec<CompletionItem>, bool, PositionEncoding), String>,
    ) {
        let Some(mut c) = self.completion.take() else {
            return;
        };
        match result {
            Err(e) => {
                if c.manual {
                    self.warn(e);
                }
                return;
            }
            Ok((items, incomplete, encoding)) => {
                c.items = items;
                c.incomplete = incomplete;
                c.encoding = encoding;
            }
        }
        let manual = c.manual;
        self.completion = Some(c);
        self.refilter();
        if self.completion.as_ref().is_some_and(|c| c.shown.is_empty()) {
            self.completion = None;
        }
        if self.completion.is_none() && manual {
            self.info("No suggestions");
        }
    }

    /// Text typed since the session started, or `None` if the cursor left the word.
    fn typed(&self) -> Option<String> {
        let c = self.completion.as_ref()?;
        let (tab, doc, sel) = self.cursor()?;
        if tab != c.tab
            || doc != c.doc
            || !sel.is_empty()
            || sel.head < c.start
            || self.focus != Focus::Editor
        {
            return None;
        }
        let buf = self.docs.get(&doc)?;
        if buf.char_to_line_col(sel.head).0 != buf.char_to_line_col(c.start.min(buf.len_chars())).0
        {
            return None;
        }
        let typed = buf.slice(CharRange::new(c.start, sel.head));
        typed.chars().all(is_word).then_some(typed)
    }

    /// Re-filters after an edit or cursor move, closing the popup when the
    /// cursor left the word or nothing matches any more.
    fn refilter(&mut self) {
        let Some(typed) = self.typed() else {
            self.completion = None;
            return;
        };
        let Some(c) = self.completion.as_mut() else {
            return;
        };
        let waiting = c.items.is_empty();
        c.filter(&typed);
        // The word as it is typed already is no suggestion.
        if c.words {
            let items = &c.items;
            c.shown.retain(|(i, _)| items[*i].label != typed);
        }
        if c.shown.is_empty() && !waiting {
            self.completion = None;
        }
    }

    /// Called after every key the editor handled. `typed` is the inserted char.
    pub(crate) fn after_editor_key(&mut self, typed: Option<char>) {
        let Some((_, doc, sel)) = self.cursor() else {
            self.completion = None;
            return;
        };
        let trigger =
            typed.filter(|c| self.completion_triggers(doc).is_some_and(|t| t.contains(c)));
        if trigger.is_some() && self.cfg.auto_complete {
            self.complete(false, trigger);
            return;
        }
        let open = self.completion.is_some();
        self.refilter();
        let Some(ch) = typed.filter(|c| is_word(*c)) else {
            return;
        };
        match &self.completion {
            Some(c) if c.incomplete => self.complete(c.manual, None),
            Some(_) => {}
            // Start a session on the first char of a word.
            None if !open && self.cfg.auto_complete && self.completion_triggers(doc).is_some() => {
                let starts_word = word_start(&self.docs[&doc], sel.head) + 1 == sel.head;
                if starts_word && !ch.is_ascii_digit() {
                    self.complete(false, None);
                }
            }
            None if !open && self.cfg.auto_complete && self.completion_triggers(doc).is_none() => {
                let start = word_start(&self.docs[&doc], sel.head);
                let number = self.docs[&doc]
                    .char_at(start)
                    .is_some_and(|c| c.is_ascii_digit());
                let enough = start + MIN_TYPED == sel.head && !number;
                self.sync_syntax(doc);
                if enough && self.words_while_typing(doc, sel.head) {
                    self.complete_words(false);
                }
            }
            None => {}
        }
    }

    /// Lets an open popup use a key. Returns true if it did.
    pub(crate) fn completion_key(&mut self, key: KeyInput) -> bool {
        let Some(c) = self.completion.as_mut() else {
            return false;
        };
        let m = key.chord.mods;
        if m.ctrl || m.alt {
            return false;
        }
        if key.chord.key == Key::Esc {
            self.completion = None;
            return true;
        }
        if c.shown.is_empty() {
            return false;
        }
        let page = c.visible().max(1);
        let last = c.shown.len() - 1;
        // Guesses must not get in the way of ending a line.
        if key.chord.key == Key::Enter && c.words && !c.picked && !c.manual {
            self.completion = None;
            return false;
        }
        let row = match key.chord.key {
            Key::Up if c.selected == 0 => last,
            Key::Up => c.selected - 1,
            Key::Down if c.selected == last => 0,
            Key::Down => c.selected + 1,
            Key::PageUp => c.selected.saturating_sub(page),
            Key::PageDown => c.selected + page,
            Key::Enter | Key::Tab => {
                let row = c.selected;
                self.accept_completion(row);
                return true;
            }
            _ => return false,
        };
        c.picked = true;
        c.select(row);
        true
    }

    /// Inserts suggestion `row` and closes the popup.
    pub(crate) fn accept_completion(&mut self, row: usize) {
        let Some(c) = self.completion.take() else {
            return;
        };
        let (Some(item), Some((tab, doc, sel))) = (c.item(row).cloned(), self.cursor()) else {
            return;
        };
        let Some(buf) = self.docs.get(&doc) else {
            return;
        };
        let head = sel.head;
        // The server's range was computed before the latest keystrokes; keep
        // its start and stretch the end to the cursor.
        let start = item
            .range
            .map_or(c.start, |r| resolve(buf, r.start, c.encoding).2.min(head));
        let mut edits: Vec<Edit> = vec![Edit::replace(
            CharRange::new(start, head),
            item.insert_text.clone(),
        )];
        for (range, text) in &item.additional_edits {
            let a = resolve(buf, range.start, c.encoding).2;
            let b = resolve(buf, range.end, c.encoding).2.max(a);
            // Ignore edits that touch the main one.
            if b <= start || a >= head {
                edits.push(Edit::replace(CharRange::new(a, b), text.clone()));
            }
        }
        // Edits apply one after another; from the end backwards none moves another.
        edits.sort_by_key(|e| std::cmp::Reverse(e.range.start));
        let inserted = item.insert_text.chars().count();
        let shift: isize = edits
            .iter()
            .filter(|e| e.range.end <= start && e.range.start < start)
            .map(|e| e.text.chars().count() as isize - e.range.len() as isize)
            .sum();
        let cursor = (start as isize + shift) as usize + inserted;
        let change = Change {
            edits,
            selection: Selection::point(cursor),
        };
        self.apply_change(tab, doc, change, false);
    }

    /// Places the popup under the word, or drops it if the cursor is off screen.
    pub(crate) fn prepare_completion(&mut self, area: Rect) {
        if self.palette.is_some() {
            self.completion = None;
        }
        // Before taking the session out: `typed` reads it.
        let typed = self.typed().unwrap_or_default();
        let cursor = view::cursor_position(self);
        let Some(mut c) = self.completion.take() else {
            return;
        };
        if c.shown.is_empty() {
            self.completion = Some(c);
            return;
        }
        let Some((x, y)) = cursor else {
            return;
        };
        c.place((x.saturating_sub(typed.width() as u16), y), area);
        let r = c.rect;
        self.frame.hits.push(r, 10, HitTarget::Overlay);
        for i in 0..c.visible().min(c.shown.len() - c.scroll) {
            let row = Rect::new(r.x + 1, r.y + 1 + i as u16, r.w.saturating_sub(2), 1);
            self.frame
                .hits
                .push(row, 11, HitTarget::OverlayRow(c.scroll + i));
        }
        self.completion = Some(c);
    }

    /// Scrolls the list by `delta` rows (mouse wheel).
    pub(crate) fn scroll_completion(&mut self, delta: isize) {
        if let Some(c) = self.completion.as_mut() {
            let max = c.shown.len().saturating_sub(c.visible());
            c.scroll = c.scroll.saturating_add_signed(delta).min(max);
        }
    }

    /// Trigger characters of `doc`'s server; `None` if it cannot complete or
    /// is not ready.
    fn completion_triggers(&self, doc: DocId) -> Option<&Vec<char>> {
        let lang = self.language_id(doc)?;
        self.completion_triggers.get(server_key(lang))?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, sort: &str) -> CompletionItem {
        CompletionItem {
            label: label.into(),
            filter_text: label.into(),
            sort_text: sort.into(),
            insert_text: label.into(),
            ..Default::default()
        }
    }

    fn session(items: Vec<CompletionItem>) -> Completion {
        Completion {
            id: 1,
            tab: TabId(1),
            doc: DocId(1),
            start: 0,
            items,
            encoding: PositionEncoding::Utf16,
            incomplete: false,
            manual: false,
            words: false,
            picked: false,
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            rect: Rect::default(),
        }
    }

    #[test]
    fn filtering_ranks_by_match_then_server_order() {
        let mut c = session(vec![
            item("to_string", "2"),
            item("len", "1"),
            item("to_owned", "1"),
        ]);
        c.filter("");
        let labels = |c: &Completion| {
            c.shown
                .iter()
                .map(|(i, _)| c.items[*i].label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&c),
            ["len", "to_owned", "to_string"],
            "server order when nothing is typed"
        );
        c.filter("tos");
        assert_eq!(labels(&c), ["to_string"]);
        assert_eq!(c.shown[0].1, [0, 1, 3], "matched chars for highlighting");
        c.filter("zz");
        assert!(c.shown.is_empty());
    }

    #[test]
    fn popup_goes_below_the_word_then_above() {
        let mut c = session((0..30).map(|i| item(&format!("item{i}"), "")).collect());
        c.filter("");
        let area = Rect::new(0, 0, 80, 24);
        c.place((10, 2), area);
        assert_eq!((c.rect.x, c.rect.y, c.rect.h), (4, 3, 12));
        assert_eq!(c.rect.w as usize, MIN_WIDTH + 2);
        c.place((10, 20), area);
        assert_eq!((c.rect.y, c.rect.h), (8, 12));
        c.select(29);
        assert_eq!((c.selected, c.scroll), (29, 20), "selection stays visible");
    }
}
