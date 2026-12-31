//! Find and replace in the active editor.

use std::ops::Range;

use clycody_core::ops::Change;
use clycody_core::{CharRange, DocId, DocVersion, Edit, Selection};
use clycody_layout::{Action, HitTarget, Key, Rect, Scope, TabId};
use regex::{Captures, Regex, RegexBuilder};

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::prompt::LineInput;

/// How the text searched for is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// Upper and lower case differ.
    pub case: bool,
    /// Whole words only.
    pub word: bool,
    /// The text is a regular expression.
    pub regex: bool,
}

impl Options {
    /// Flips the option of `Alt+C`, `Alt+W` or `Alt+R`. Returns whether
    /// `key` is one of them.
    pub fn toggle(&mut self, key: KeyInput) -> bool {
        let m = key.chord.mods;
        let flag = match key.chord.key {
            Key::Char('c') => &mut self.case,
            Key::Char('w') => &mut self.word,
            Key::Char('r') => &mut self.regex,
            _ => return false,
        };
        let ours = m.alt && !m.ctrl && !m.shift;
        *flag ^= ours;
        ours
    }

    /// Compiles `text`. `None`: nothing to search for.
    pub fn compile(self, text: &str) -> Result<Option<Regex>, String> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut pattern = if self.regex {
            text.to_string()
        } else {
            regex::escape(text)
        };
        if self.word {
            pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(!self.case)
            .multi_line(true)
            .build()
            .map(Some)
            .map_err(|e| {
                // The last line says what is wrong; the rest quotes the pattern.
                let e = e.to_string();
                let last = e.lines().last().unwrap_or_default();
                last.trim_start_matches("error: ").to_string()
            })
    }
}

/// Non-empty matches in `text`, as byte ranges.
pub fn matches<'a>(re: &'a Regex, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    re.find_iter(text)
        .map(|m| m.range())
        .filter(|r| !r.is_empty())
}

/// Columns for the match count, or what is wrong with the query.
pub(crate) const COUNT_WIDTH: u16 = 20;
/// Columns for the labels before the fields, and for the option buttons.
const LABELS: u16 = 9;
const BUTTONS: u16 = 11;

/// The text field being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Field {
    /// Text to find.
    #[default]
    Query,
    /// Replacement.
    Replace,
}

/// What `matches` was computed from.
type Synced = (DocId, DocVersion, String, Options);

/// State of the find bar. The last search survives closing it.
#[derive(Debug, Default)]
pub struct Find {
    /// On screen.
    pub open: bool,
    /// The bar gets the keys, not the text.
    pub focused: bool,
    /// The replacement row is shown.
    pub replacing: bool,
    /// Field being edited.
    pub field: Field,
    /// Text to find.
    pub query: LineInput,
    /// Replacement.
    pub replacement: LineInput,
    /// Search options (shared with the workspace search).
    pub options: Options,
    /// Matches in the active document, in order.
    pub matches: Vec<CharRange>,
    /// The match selected in the editor.
    pub current: Option<usize>,
    /// Why the query is invalid.
    pub error: Option<String>,
    /// Bar drawn this frame.
    pub rect: Rect,
    /// Typing searches from here.
    from: usize,
    synced: Option<Synced>,
}

impl Find {
    fn input(&mut self) -> &mut LineInput {
        match self.field {
            Field::Query => &mut self.query,
            Field::Replace => &mut self.replacement,
        }
    }

    /// Text field of the first row.
    pub fn field_rect(&self) -> Rect {
        let r = self.rect;
        let w = r.w.saturating_sub(LABELS + COUNT_WIDTH + 1 + BUTTONS);
        let w = w.clamp(8.min(r.w.saturating_sub(LABELS)), 60);
        Rect::new(r.x + LABELS.min(r.w), r.y, w, r.h.min(1))
    }

    /// Matches overlapping `chars`.
    pub fn visible(&self, chars: Range<usize>) -> &[CharRange] {
        let first = self.matches.partition_point(|m| m.end <= chars.start);
        let last = self.matches.partition_point(|m| m.start < chars.end);
        &self.matches[first..last.max(first)]
    }
}

impl App {
    /// Opens the find bar, with the selected text if it is on one line.
    pub(crate) fn open_find(&mut self, replacing: bool) {
        let Some((_, _, sel, text)) = self.selected_text() else {
            return self.info("Open a file to search in it");
        };
        self.hover = None;
        self.completion = None;
        self.focus = Focus::Editor;
        let f = &mut self.find;
        if !text.is_empty() && !text.contains('\n') {
            f.query = LineInput::new(text.clone(), text.len());
        }
        f.open = true;
        f.focused = true;
        f.replacing = replacing;
        f.field = Field::Query;
        f.from = sel.range().start;
        self.sync_find();
    }

    pub(crate) fn close_find(&mut self) {
        self.find.open = false;
        self.find.focused = false;
    }

    /// Whether keys go to the find bar.
    pub(crate) fn find_has_keys(&self) -> bool {
        self.find.open && self.find.focused && self.focus == Focus::Editor
    }

    /// Brings the matches up to date with the document and the query.
    pub(crate) fn sync_find(&mut self) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return self.close_find();
        };
        let buf = &self.docs[&doc];
        let f = &mut self.find;
        let fresh = f.synced.as_ref().is_some_and(|(d, v, q, o)| {
            (*d, *v, q.as_str(), *o) == (doc, buf.version(), f.query.text(), f.options)
        });
        if !fresh {
            let compiled = f.options.compile(f.query.text());
            f.error = compiled.as_ref().err().cloned();
            f.matches = match compiled {
                Ok(Some(re)) => {
                    let rope = buf.rope();
                    matches(&re, &buf.text())
                        .map(|m| {
                            CharRange::new(rope.byte_to_char(m.start), rope.byte_to_char(m.end))
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let query = f.query.text().to_string();
            f.synced = Some((doc, buf.version(), query, f.options));
        }
        let sel = self.views.get(&tab).map(|v| v.sel.range());
        f.current = sel.and_then(|s| f.matches.iter().position(|m| *m == s));
    }

    /// Selects the first match starting at `from` or later, wrapping around.
    fn select_match_from(&mut self, tab: TabId, from: usize) {
        let list = &self.find.matches;
        let i = list.partition_point(|m| m.start < from);
        if let Some(m) = list.get(i).or(list.first()) {
            let sel = Selection::new(m.start, m.end);
            self.set_selection(tab, sel);
        }
        self.sync_find();
    }

    /// Selects the next or previous match.
    pub(crate) fn find_step(&mut self, forward: bool) {
        self.sync_find();
        let Some((_, tab, _)) = self.active_editor() else {
            return;
        };
        if self.find.matches.is_empty() {
            return self.info(match self.find.query.text() {
                "" => "Nothing to find yet (Ctrl+F)".to_string(),
                q => format!("No matches for \"{q}\""),
            });
        }
        let sel = self.views[&tab].sel.range();
        let list = &self.find.matches;
        let from = if forward {
            // From the cursor, but never the same match again.
            if self.find.current.is_some() {
                sel.end
            } else {
                sel.start
            }
        } else {
            let before = list.partition_point(|m| m.start < sel.start);
            list[before.checked_sub(1).unwrap_or(list.len() - 1)].start
        };
        self.select_match_from(tab, from);
    }

    /// Each match with its replacement, in document order.
    fn replacements(&self, doc: DocId) -> Vec<(CharRange, String)> {
        let f = &self.find;
        let Ok(Some(re)) = f.options.compile(f.query.text()) else {
            return Vec::new();
        };
        let buf = &self.docs[&doc];
        let with = f.replacement.text();
        let template = with.replace("\\n", "\n").replace("\\t", "\t");
        let expand = |c: &Captures<'_>| {
            if !f.options.regex {
                return with.to_string();
            }
            let mut out = String::new();
            c.expand(&template, &mut out);
            out
        };
        re.captures_iter(&buf.text())
            .filter(|c| !c[0].is_empty())
            .map(|c| {
                let m = c.get(0).expect("the whole match").range();
                let rope = buf.rope();
                let range = CharRange::new(rope.byte_to_char(m.start), rope.byte_to_char(m.end));
                (range, expand(&c))
            })
            .collect()
    }

    /// Replaces the selected match and goes to the next one.
    fn replace_one(&mut self) {
        self.sync_find();
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let Some(i) = self.find.current else {
            return self.find_step(true);
        };
        let Some((range, text)) = self.replacements(doc).into_iter().nth(i) else {
            return;
        };
        let end = range.start + text.chars().count();
        let change = Change {
            edits: vec![Edit { range, text }],
            selection: Selection::point(end),
        };
        self.apply_change(tab, doc, change, false);
        self.sync_find();
        self.select_match_from(tab, end);
    }

    /// Replaces every match, as one undo step.
    fn replace_all(&mut self) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let mut edits: Vec<Edit> = self
            .replacements(doc)
            .into_iter()
            .map(|(range, text)| Edit { range, text })
            .collect();
        let n = edits.len();
        let Some(first) = edits.first().map(|e| e.range.start) else {
            return self.find_step(true);
        };
        // Edits apply one after another; from the end, none moves the rest.
        edits.reverse();
        let change = Change {
            edits,
            selection: Selection::point(first),
        };
        self.apply_change(tab, doc, change, false);
        self.sync_find();
        let s = if n == 1 { "" } else { "es" };
        self.info(format!("Replaced {n} match{s} (Ctrl+Z undoes all)"));
    }

    /// Handles a key while the bar has the focus. Returns false to let a
    /// shortcut run.
    pub(crate) fn find_key(&mut self, key: KeyInput) -> bool {
        let m = key.chord.mods;
        match key.chord.key {
            Key::Esc => self.close_find(),
            Key::Enter if m.alt && self.find.replacing => self.replace_all(),
            Key::Enter if self.find.field == Field::Replace => self.replace_one(),
            Key::Enter => self.find_step(!m.shift),
            Key::Down => self.find_step(true),
            Key::Up => self.find_step(false),
            Key::Tab | Key::BackTab => {
                self.find.replacing = true;
                self.find.field = match self.find.field {
                    Field::Query => Field::Replace,
                    Field::Replace => Field::Query,
                };
            }
            Key::Char('v') if m.ctrl && !m.alt && !m.shift => {
                let text = self.clipboard.clone();
                self.find_paste(&text);
            }
            _ if self.find.options.toggle(key) || self.find.input().key(key) => self.find_typed(),
            _ => {
                let action = self
                    .keymap
                    .resolve(&[Scope::Editor, Scope::Global], key.chord);
                // These would act on the text behind the bar.
                return matches!(
                    action,
                    None | Some(Action::EditSelectAll | Action::EditCopy | Action::EditCut)
                );
            }
        }
        true
    }

    /// Pastes into the bar.
    pub(crate) fn find_paste(&mut self, text: &str) {
        self.find.input().insert(text);
        self.find_typed();
    }

    /// Searches again after the query changed, from where the search began.
    fn find_typed(&mut self) {
        self.sync_find();
        if self.find.field == Field::Query {
            if let Some((_, tab, _)) = self.active_editor() {
                self.select_match_from(tab, self.find.from);
            }
        }
    }

    /// A click. Returns whether it was on the bar.
    pub(crate) fn find_click(&mut self, col: u16, row: u16) -> bool {
        let f = &mut self.find;
        if !f.open || !f.rect.contains(col, row) {
            f.focused = false;
            return false;
        }
        f.focused = true;
        f.field = if row == f.rect.y {
            Field::Query
        } else {
            Field::Replace
        };
        self.focus = Focus::Editor;
        true
    }

    /// Takes the rows of the bar from the top of the active editor.
    pub(crate) fn prepare_find(&mut self) {
        self.find.rect = Rect::default();
        if !self.find.open {
            return;
        }
        self.sync_find();
        let rows = if self.find.replacing { 2 } else { 1 };
        let pane = self.ws.focused();
        let Some(pl) = self.frame.panes.iter_mut().find(|p| p.pane == pane) else {
            return;
        };
        let (bar, body) = pl.body.take_top(rows);
        if self.find.open && body.h > 0 {
            pl.body = body;
            self.find.rect = bar;
            self.frame.hits.push(bar, 5, HitTarget::Overlay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, query: &str, case: bool, word: bool, regex: bool) -> Vec<String> {
        let o = Options { case, word, regex };
        let re = o.compile(query).unwrap().unwrap();
        matches(&re, text).map(|m| text[m].to_string()).collect()
    }

    #[test]
    fn options_change_what_matches() {
        let t = "cat Cat concat (cat) É é a.c";
        assert_eq!(found(t, "cat", false, false, false).len(), 4);
        assert_eq!(found(t, "cat", true, false, false).len(), 3);
        assert_eq!(found(t, "cat", false, true, false), ["cat", "Cat", "cat"]);
        assert_eq!(found(t, "(cat)", false, true, false), ["(cat)"]);
        assert_eq!(found(t, "é", false, false, false), ["É", "é"]);
        assert_eq!(found(t, "a.c", false, false, false), ["a.c"]);
        assert_eq!(found(t, "c.t", true, false, true).len(), 3);
        assert_eq!(found("ab\nab", "^a|x*", true, false, true), ["a", "a"]);
    }

    #[test]
    fn bad_patterns_explain_themselves() {
        let o = Options {
            regex: true,
            ..Default::default()
        };
        assert_eq!(o.compile("(a").unwrap_err(), "unclosed group");
        assert!(o.compile("").unwrap().is_none());
    }
}
