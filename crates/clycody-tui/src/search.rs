//! Search in every file of the workspace. It runs on its own thread; results
//! arrive in batches in the Search tab (`search_ui`).

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ignore::overrides::{Override, OverrideBuilder};
use regex::Regex;

use crate::find::matches;
use crate::nav::Place;
use crate::walk::walk_files;

/// The search stops here: nobody reads more.
pub(crate) const MAX_HITS: usize = 5_000;
/// Larger files are skipped (generated or data).
const MAX_FILE: u64 = 4 << 20;
/// Bytes looked at to tell text from binary.
const HEAD: u64 = 8_000;
/// Files read at once, and the threads that read them.
const CHUNK: usize = 256;
const MAX_THREADS: usize = 8;
/// Longest line text kept for the list, in chars.
const MAX_TEXT: usize = 200;
/// Context kept before a match in a line that is cut.
const LEAD: usize = 40;
/// Hits collected before they are shown.
const BATCH: usize = 200;
/// Fewer are shown after this long.
const BATCH_TIME: Duration = Duration::from_millis(100);

/// A search for the worker thread.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    /// Repeated in every batch.
    pub id: u64,
    /// Folder searched.
    pub root: PathBuf,
    /// What to find.
    pub regex: Regex,
    /// Files to look in; `None`: all.
    pub files: Option<Override>,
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
    let current = || latest.load(Ordering::Relaxed) == req.id;
    let filter = req.files.as_ref();
    let mut total = 0;
    let mut sent = Instant::now();
    let mut hits = Vec::new();
    let mut chunk = Vec::with_capacity(CHUNK);
    // Searches the files collected. Returns whether to go on.
    let mut search = |chunk: &mut Vec<PathBuf>, last: bool| {
        hits.extend(search_files(req, chunk, MAX_HITS - total, &current));
        chunk.clear();
        let full = total + hits.len() >= MAX_HITS;
        if !current() {
            return false;
        }
        let waited = !hits.is_empty() && sent.elapsed() >= BATCH_TIME;
        if last || full || hits.len() >= BATCH || waited {
            sent = Instant::now();
            total += hits.len();
            return emit(batch(std::mem::take(&mut hits), last || full)) && !full;
        }
        true
    };
    let mut going = true;
    walk_files(&req.root, req.hide_ignored, |path, _| {
        if filter.is_some_and(|f| f.matched(&path, false).is_ignore()) {
            return current();
        }
        chunk.push(path);
        if chunk.len() == CHUNK {
            going = search(&mut chunk, false);
        }
        going
    });
    if going {
        search(&mut chunk, true);
    }
}

/// The first `limit` matches in `files`, in their order, read by several
/// threads.
fn search_files(
    req: &SearchRequest,
    files: &[PathBuf],
    limit: usize,
    current: &(impl Fn() -> bool + Sync),
) -> Vec<Place> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        while let Some((i, path)) = Some(next.fetch_add(1, Ordering::Relaxed))
            .and_then(|i| Some((i, files.get(i)?)))
            .filter(|_| current())
        {
            let text = match req.unsaved.get(path) {
                Some(text) => Some(text.clone()),
                None => read(path),
            };
            let mut hits = Vec::new();
            if let Some(text) = text {
                search_text(&req.regex, path, &text, limit, &mut hits);
            }
            if !hits.is_empty() {
                found.push((i, hits));
            }
        }
        found
    };
    let mut found: Vec<(usize, Vec<Place>)> = std::thread::scope(|s| {
        let threads = threads.min(files.len());
        let jobs: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        let done = jobs.into_iter().map(|j| j.join().unwrap_or_default());
        done.flatten().collect()
    });
    found.sort_by_key(|(i, _)| *i);
    let hits = found.into_iter().flat_map(|(_, hits)| hits);
    hits.take(limit).collect()
}

/// Text of a file, unless it is huge, binary or unreadable.
fn read(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size > MAX_FILE {
        return None;
    }
    // Build output is mostly binary: its start is enough to tell.
    let mut bytes = Vec::with_capacity(size as usize);
    file.by_ref().take(HEAD).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    // Same normalization as an open document, so columns agree.
    Some(match text.contains('\r') {
        true => text.replace("\r\n", "\n"),
        false => text,
    })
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

/// Reads a list of files to look in: names and folders separated by commas,
/// with `*` for anything and `!` before those to leave out. `None`: all.
pub fn file_filter(root: &Path, text: &str) -> Result<Option<Override>, String> {
    let parts = text.split(',').map(str::trim);
    let parts = parts.map(|p| match p.strip_prefix('!') {
        Some(rest) => ("!", rest),
        None => ("", p),
    });
    let clean = |(not, p): (&'static str, &str)| {
        let p = p
            .trim()
            .trim_start_matches("./")
            .trim_matches('/')
            .to_string();
        (not, p)
    };
    let mut parts: Vec<_> = parts.map(clean).filter(|(_, p)| !p.is_empty()).collect();
    if parts.is_empty() {
        return Ok(None);
    }
    // The last one that matches wins: what is left out goes last.
    parts.sort_by_key(|(not, _)| *not);
    let mut all = OverrideBuilder::new(root);
    for (not, p) in parts {
        // A bare name is anywhere, a path starts at the workspace.
        let anywhere = if p.contains('/') { "" } else { "**/" };
        for inside in ["", "/**"] {
            let glob = format!("{not}/{anywhere}{p}{inside}");
            all.add(&glob)
                .map_err(|_| format!("\"{p}\" is not a valid file pattern"))?;
        }
    }
    all.build().map(Some).map_err(|e| e.to_string())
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
            files: None,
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
        req.files = file_filter(&d, "*.txt, !sub").unwrap();
        let only = go(&req, 1);
        assert!(only[0].hits.iter().all(|p| p.path == d.join("a.txt")));
        assert_eq!(only[0].hits.len(), 2);
        req.files = None;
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

    #[test]
    fn file_filters() {
        let root = Path::new("/w");
        let all = [
            "a.php",
            "src/a.php",
            "src/b.js",
            "vendor/x/c.php",
            "web/src/d.js",
        ];
        let kept = |text: &str| -> Vec<&str> {
            let f = file_filter(root, text).unwrap();
            let keep = |p: &&str| {
                let hit = f.as_ref().map(|f| f.matched(root.join(p), false));
                !hit.is_some_and(|m| m.is_ignore())
            };
            all.into_iter().filter(keep).collect()
        };
        assert_eq!(kept(" , "), all);
        assert_eq!(kept("*.php"), ["a.php", "src/a.php", "vendor/x/c.php"]);
        assert_eq!(kept("!vendor/, *.php"), ["a.php", "src/a.php"]);
        assert_eq!(kept("src"), ["src/a.php", "src/b.js", "web/src/d.js"]);
        assert_eq!(kept("./web/src"), ["web/src/d.js"]);
        assert_eq!(kept("!*.js"), ["a.php", "src/a.php", "vendor/x/c.php"]);
        assert!(file_filter(root, "[a").unwrap_err().contains("[a"));
    }
}
