//! Search in every file of the workspace. It runs on its own thread; results
//! arrive in batches in the bottom panel.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use regex::Regex;

use crate::app::App;
use crate::find::matches;
use crate::input::KeyInput;
use crate::nav::{Panel, Place, Places};
use crate::prompt::{LineInput, Purpose};
use crate::walk::walk_files;

/// The search stops here: nobody reads more.
const MAX_HITS: usize = 5_000;
/// Larger files are skipped (generated or data).
const MAX_FILE: u64 = 4 << 20;
/// Longest line text kept for the list, in chars.
const MAX_TEXT: usize = 200;
/// Context kept before a match in a line that is cut.
const LEAD: usize = 40;
/// Hits collected before they are shown.
const BATCH: usize = 200;

const TITLE: &str = "SEARCH";

/// A search for the worker thread.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    /// Repeated in every batch.
    pub id: u64,
    /// Folder searched.
    pub root: PathBuf,
    /// What to find.
    pub regex: Regex,
    /// Text of documents with unsaved changes, which wins over the disk.
    pub unsaved: HashMap<PathBuf, String>,
    /// Leave out what Git ignores.
    pub hide_ignored: bool,
}

/// Some results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchBatch {
    /// [`SearchRequest::id`].
    pub id: u64,
    /// Matches found since the last batch.
    pub hits: Vec<Place>,
    /// Last batch.
    pub done: bool,
}

/// Runs `req`, passing batches to `emit`. Stops when `latest` moves on to
/// another search or `emit` returns false.
pub fn run(req: &SearchRequest, latest: &AtomicU64, mut emit: impl FnMut(SearchBatch) -> bool) {
    let batch = |hits, done| SearchBatch {
        id: req.id,
        hits,
        done,
    };
    let mut hits = Vec::new();
    let mut total = 0;
    let mut stopped = false;
    walk_files(&req.root, req.hide_ignored, |path, _| {
        if latest.load(Ordering::Relaxed) != req.id {
            stopped = true;
            return false;
        }
        let text = match req.unsaved.get(&path) {
            Some(text) => Some(text.clone()),
            None => read(&path),
        };
        let before = hits.len();
        if let Some(text) = text {
            search_text(&req.regex, &path, &text, MAX_HITS - total, &mut hits);
        }
        total += hits.len() - before;
        if total >= MAX_HITS {
            return false;
        }
        if hits.len() >= BATCH {
            stopped = !emit(batch(std::mem::take(&mut hits), false));
        }
        !stopped
    });
    if stopped {
        return;
    }
    emit(batch(hits, true));
}

/// Text of a file, unless it is huge, binary or unreadable.
fn read(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let binary = bytes.iter().take(8000).any(|b| *b == 0);
    // Same normalization as an open document, so columns agree.
    (!binary).then(|| String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
}

fn search_text(re: &Regex, path: &Path, text: &str, limit: usize, out: &mut Vec<Place>) {
    let (mut line, mut line_start) = (0, 0);
    for m in matches(re, text).take(limit) {
        // Matches come in order, so lines are counted once.
        let skipped = &text[line_start..m.start];
        if let Some(last) = skipped.rfind('\n') {
            line += skipped.matches('\n').count();
            line_start += last + 1;
        }
        let content = text[line_start..].lines().next().unwrap_or_default();
        let end = m.end.min(line_start + content.len()).max(m.start);
        let col = text[line_start..m.start].chars().count();
        let len = text[m.start..end].chars().count();
        let (shown, mark) = excerpt(content, col..col + len);
        out.push(Place {
            path: path.to_path_buf(),
            line,
            col,
            text: shown,
            mark,
        });
    }
}

/// `line` without indentation and cut to a readable length around `mark`
/// (chars), with `mark` moved along.
fn excerpt(line: &str, mark: Range<usize>) -> (String, Range<usize>) {
    let indent = line.chars().take_while(|c| c.is_whitespace()).count();
    let mut skip = indent.min(mark.start);
    if line.chars().count() - skip > MAX_TEXT {
        skip = skip.max(mark.start.saturating_sub(LEAD));
    }
    let text: String = line.chars().skip(skip).take(MAX_TEXT).collect();
    let shown = text.chars().count();
    let at = |i: usize| (i - skip).min(shown);
    (text, at(mark.start)..at(mark.end))
}

impl App {
    /// Asks what to search for in the workspace.
    pub(crate) fn ask_search(&mut self) {
        let selected = self
            .selected_text()
            .map(|(_, _, _, text)| text)
            .filter(|t| !t.is_empty() && !t.contains('\n'));
        let text = selected.unwrap_or_else(|| self.last_search.clone());
        let input = LineInput::new(text.clone(), text.len());
        let note = self.search_note();
        self.open_prompt(
            Purpose::Search,
            " Search in Workspace ".into(),
            Some(input),
            &note,
        );
    }

    fn search_note(&self) -> String {
        let o = self.find.options;
        let state = |on: bool| if on { "on" } else { "off" };
        format!(
            "Alt+C match case: {} · Alt+W whole word: {} · Alt+R regex: {}",
            state(o.case),
            state(o.word),
            state(o.regex)
        )
    }

    /// Handles the option keys of the search prompt.
    pub(crate) fn search_option_key(&mut self, key: KeyInput) -> bool {
        let searching = self
            .prompt
            .as_ref()
            .is_some_and(|p| p.purpose == Purpose::Search);
        if !searching || !self.find.options.toggle(key) {
            return false;
        }
        let note = self.search_note();
        if let Some(p) = self.prompt.as_mut() {
            p.note = note;
            p.failed = false;
        }
        true
    }

    /// Queues a workspace search for `text`.
    pub(crate) fn start_search(&mut self, text: &str) -> Result<(), String> {
        let regex = self.find.options.compile(text)?;
        let regex = regex.ok_or("type what to search for")?;
        self.last_search = text.to_string();
        self.search_id += 1;
        self.places = Places {
            title: TITLE,
            ..Default::default()
        };
        let unsaved = self
            .docs
            .values()
            .filter(|b| b.is_dirty())
            .filter_map(|b| Some((b.path()?.to_path_buf(), b.text())))
            .collect();
        self.search_out = Some(SearchRequest {
            id: self.search_id,
            root: self.root.clone(),
            regex,
            unsaved,
            hide_ignored: self.settings().files.hide_ignored,
        });
        self.info(format!("Searching for \"{text}\"…"));
        Ok(())
    }

    /// Adds results of the running search to the panel.
    pub fn search_batch(&mut self, batch: SearchBatch) {
        // Another list may have replaced this one meanwhile.
        if batch.id != self.search_id || self.places.title != TITLE {
            return;
        }
        let first = self.places.rows.is_empty();
        self.places.rows.extend(batch.hits);
        let n = self.places.rows.len();
        if first && n > 0 {
            self.show_panel(Panel::Places);
        }
        if !batch.done {
            return;
        }
        let q = &self.last_search;
        let text = match n {
            0 => format!("No results for \"{q}\""),
            1 => format!("1 result for \"{q}\""),
            MAX_HITS.. => format!("First {MAX_HITS} results for \"{q}\""),
            _ => format!("{n} results for \"{q}\""),
        };
        self.info(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(text: &str, re: &str) -> Vec<(usize, usize, String)> {
        let mut out = Vec::new();
        search_text(&Regex::new(re).unwrap(), Path::new("f"), text, 99, &mut out);
        out.into_iter()
            .map(|p| {
                let marked = p.text.chars().skip(p.mark.start).take(p.mark.len());
                (p.line, p.col, marked.collect())
            })
            .collect()
    }

    #[test]
    fn lines_columns_and_marks() {
        let got = place("é foo\n\n  foo foo\nx", "foo");
        let foo = || "foo".to_string();
        assert_eq!(got, [(0, 2, foo()), (2, 2, foo()), (2, 6, foo())]);
        assert_eq!(place("ab\ncd", "b\nc"), [(0, 1, "b".into())]);
        assert_eq!(place("a\n  b", r"\s+b"), [(0, 1, "".into())]);
        let long = format!("{}needle{}", "x".repeat(1000), "y".repeat(1000));
        assert_eq!(place(&long, "needle"), [(0, 1000, "needle".into())]);
    }

    #[test]
    fn walks_the_workspace() {
        let d = std::env::temp_dir().join(format!("clycody-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        for (name, text) in [
            ("a.txt", "needle on disk"),
            ("sub/b.txt", "x\r\nneedle"),
            ("bin", "\0needle"),
            (".gitignore", "skipped"),
            ("skipped", "needle"),
        ] {
            fs::write(d.join(name), text).unwrap();
        }
        let mut req = SearchRequest {
            id: 1,
            root: d.clone(),
            regex: Regex::new("needle").unwrap(),
            unsaved: HashMap::from([(d.join("a.txt"), "needle needle".into())]),
            hide_ignored: true,
        };
        let go = |req: &SearchRequest, latest: u64| {
            let mut out = Vec::new();
            run(req, &AtomicU64::new(latest), |b| {
                out.push(b);
                true
            });
            out
        };
        let got = go(&req, 1);
        assert_eq!(got.len(), 1);
        assert!(got[0].done);
        let names: Vec<_> = got[0]
            .hits
            .iter()
            .map(|p| (p.path.clone(), p.line))
            .collect();
        let (a, b) = (d.join("a.txt"), d.join("sub/b.txt"));
        assert_eq!(names, [(a.clone(), 0), (a, 0), (b, 1)]);
        req.hide_ignored = false;
        let last = go(&req, 1)[0].hits.last().unwrap().path.clone();
        assert_eq!(last, d.join("skipped"), "ignored files come last");
        assert!(go(&req, 2).is_empty(), "a newer search cancels it");

        fs::write(d.join("many"), "needle\n".repeat(MAX_HITS + 50)).unwrap();
        req.unsaved.clear();
        let total: usize = go(&req, 1).iter().map(|b| b.hits.len()).sum();
        assert_eq!(total, MAX_HITS);
        let _ = fs::remove_dir_all(d);
    }
}
