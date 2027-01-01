//! Command palette model: input line, mode prefixes and fuzzy ranking.
//!
//! | Prefix | Mode |
//! |---|---|
//! | none | files |
//! | `>` | commands |
//! | `:` | go to line |
//!
//! The command center is the same input with everything as candidates.

/// Palette mode, derived from the query prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Fuzzy file finder.
    Files,
    /// Command list.
    Commands,
    /// `line[:col]` jump.
    GotoLine,
    /// Commands, tabs, files, settings and themes together.
    Everything,
}

/// Palette input state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Palette {
    /// Full query, including the mode prefix.
    pub query: String,
    /// Highlighted row.
    pub selected: usize,
    /// First visible row.
    pub scroll: usize,
    /// Opened as the command center.
    everything: bool,
}

impl Palette {
    /// Palette pre-filled with `prefix` (`""`, `">"` or `":"`).
    pub fn with_prefix(prefix: &str) -> Self {
        Self {
            query: prefix.to_string(),
            ..Self::default()
        }
    }

    /// The command center.
    pub fn everything() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    /// Current mode.
    pub fn mode(&self) -> Mode {
        match self.query.chars().next() {
            Some('>') => Mode::Commands,
            Some(':') => Mode::GotoLine,
            _ if self.everything => Mode::Everything,
            _ => Mode::Files,
        }
    }

    /// Query without the mode prefix, trimmed.
    pub fn needle(&self) -> &str {
        match self.mode() {
            Mode::Files | Mode::Everything => self.query.trim(),
            _ => self.query[1..].trim(),
        }
    }

    /// Appends text and resets the selection.
    pub fn push(&mut self, text: &str) {
        self.query.push_str(text);
        self.selected = 0;
        self.scroll = 0;
    }

    /// Deletes the last char; returns false if the query was already empty.
    pub fn backspace(&mut self) -> bool {
        let had = self.query.pop().is_some();
        self.selected = 0;
        self.scroll = 0;
        had
    }

    /// Moves the highlight by `delta` within `len` rows, keeping it inside a
    /// `visible`-row window.
    pub fn move_selection(&mut self, delta: isize, len: usize, visible: usize) {
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        self.ensure_visible(visible);
    }

    /// Scrolls so the highlight is within a `visible`-row window.
    pub fn ensure_visible(&mut self, visible: usize) {
        let visible = visible.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }
    }

    /// Parses the go-to-line query into 0-based `(line, col)`.
    pub fn goto_target(&self) -> Option<(usize, usize)> {
        let mut it = self.needle().splitn(2, [':', ',']);
        let line: usize = it.next()?.trim().parse().ok()?;
        let col: usize = it.next().and_then(|c| c.trim().parse().ok()).unwrap_or(1);
        Some((line.saturating_sub(1), col.saturating_sub(1)))
    }
}

/// A ranked candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    /// Index into the candidate list.
    pub index: usize,
    /// Higher is better.
    pub score: i32,
    /// Matched char positions in the candidate.
    pub positions: Vec<usize>,
}

const SCORE_MATCH: i32 = 16;
const BONUS_CONSECUTIVE: i32 = 40;
const BONUS_START: i32 = 30;
const BONUS_SEPARATOR: i32 = 24;
const BONUS_CAMEL: i32 = 18;
const BONUS_BASENAME: i32 = 10;
const PENALTY_GAP: i32 = 2;
const NEG: i32 = i32::MIN / 4;

/// Smart-case subsequence match with fzy-style scoring. `None` if `pattern`
/// is not a subsequence of `candidate`. An empty pattern matches everything.
pub fn fuzzy(pattern: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let pat: Vec<char> = pattern.chars().filter(|c| !c.is_whitespace()).collect();
    let cand: Vec<char> = candidate.chars().collect();
    if pat.is_empty() {
        return Some((0, Vec::new()));
    }
    let case_sensitive = pat.iter().any(|c| c.is_uppercase());
    let eq = |a: char, b: char| {
        if case_sensitive {
            a == b
        } else {
            a.to_lowercase().eq(b.to_lowercase())
        }
    };
    let (m, n) = (pat.len(), cand.len());
    if m > n {
        return None;
    }
    // Cheap subsequence check first.
    let mut k = 0;
    for &c in &cand {
        if k < m && eq(pat[k], c) {
            k += 1;
        }
    }
    if k < m {
        return None;
    }
    let base = candidate
        .rfind(['/', '\\'])
        .map(|b| candidate[..=b].chars().count())
        .unwrap_or(0);
    let bonus: Vec<i32> = (0..n)
        .map(|j| {
            let mut b = if j == 0 {
                BONUS_START
            } else {
                let prev = cand[j - 1];
                if matches!(prev, '/' | '\\') {
                    BONUS_START
                } else if matches!(prev, '_' | '-' | '.' | ' ') {
                    BONUS_SEPARATOR
                } else if prev.is_lowercase() && cand[j].is_uppercase() {
                    BONUS_CAMEL
                } else {
                    0
                }
            };
            if j >= base {
                b += BONUS_BASENAME;
            }
            b
        })
        .collect();
    // d[i][j]: best score with pat[i] matched exactly at cand[j].
    // s[i][j]: best score with pat[..=i] matched within cand[..=j].
    let mut d = vec![vec![NEG; n]; m];
    let mut s = vec![vec![NEG; n]; m];
    for i in 0..m {
        let mut best = NEG;
        for j in 0..n {
            if eq(pat[i], cand[j]) {
                let score = if i == 0 {
                    SCORE_MATCH + bonus[j] - PENALTY_GAP * j.min(8) as i32
                } else if j > 0 {
                    let via_gap = s[i - 1][j - 1].saturating_add(SCORE_MATCH + bonus[j]);
                    let via_run = d[i - 1][j - 1].saturating_add(SCORE_MATCH + BONUS_CONSECUTIVE);
                    via_gap.max(via_run)
                } else {
                    NEG
                };
                d[i][j] = score;
            }
            best = (best.saturating_sub(PENALTY_GAP)).max(d[i][j]);
            s[i][j] = best;
        }
    }
    let total = s[m - 1][n - 1];
    if total <= NEG / 2 {
        return None;
    }
    // Traceback.
    let mut positions = vec![0; m];
    let mut j = n;
    let mut must_run = false;
    for i in (0..m).rev() {
        loop {
            j -= 1;
            let take = d[i][j] > NEG / 2 && (must_run || d[i][j] >= s[i][j]) && (i == 0 || j > 0);
            if take {
                positions[i] = j;
                must_run = i > 0
                    && d[i - 1].get(j.wrapping_sub(1)).is_some_and(|&p| {
                        p > NEG / 2 && p.saturating_add(SCORE_MATCH + BONUS_CONSECUTIVE) == d[i][j]
                    });
                break;
            }
            if j == 0 {
                return None;
            }
        }
    }
    Some((total - (n as i32) / 8, positions))
}

/// Ranks `candidates` against `pattern`, best first, keeping at most `limit`.
/// Ties keep the original order.
pub fn rank<S: AsRef<str> + Sync>(pattern: &str, candidates: &[S], limit: usize) -> Vec<Ranked> {
    let part = |offset: usize, part: &[S]| -> Vec<Ranked> {
        let scored = part.iter().enumerate().filter_map(|(i, c)| {
            let (score, positions) = fuzzy(pattern, c.as_ref())?;
            Some(Ranked {
                index: offset + i,
                score,
                positions,
            })
        });
        best(scored.collect(), limit)
    };
    if candidates.len() < PARALLEL || pattern.is_empty() {
        return part(0, candidates);
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
    let size = candidates.len().div_ceil(threads);
    let found = std::thread::scope(|s| {
        let chunks = candidates.chunks(size).enumerate();
        let jobs: Vec<_> = chunks
            .map(|(i, chunk)| s.spawn(move || part(i * size, chunk)))
            .collect();
        let results = jobs.into_iter().map(|j| j.join().unwrap_or_default());
        results.flatten().collect()
    });
    best(found, limit)
}

/// Lists longer than this are ranked on several threads.
const PARALLEL: usize = 4_000;
const MAX_THREADS: usize = 8;

fn best(mut all: Vec<Ranked>, limit: usize) -> Vec<Ranked> {
    all.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    all.truncate(limit);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_needle() {
        let mut p = Palette::with_prefix(">");
        assert_eq!(p.mode(), Mode::Commands);
        p.push(" split ");
        assert_eq!(p.needle(), "split");
        assert!(p.backspace());
        p.query.clear();
        assert!(!p.backspace());
        assert_eq!(p.mode(), Mode::Files);
        p.push("src/main");
        assert_eq!(p.needle(), "src/main");
        let g = Palette::with_prefix(":42:7");
        assert_eq!(g.mode(), Mode::GotoLine);
        assert_eq!(g.goto_target(), Some((41, 6)));
        assert_eq!(Palette::with_prefix(":3").goto_target(), Some((2, 0)));
        assert_eq!(Palette::with_prefix(":x").goto_target(), None);
        let mut all = Palette::everything();
        assert_eq!(all.mode(), Mode::Everything);
        all.push("theme");
        assert_eq!((all.mode(), all.needle()), (Mode::Everything, "theme"));
    }

    #[test]
    fn selection_window() {
        let mut p = Palette::default();
        p.move_selection(5, 0, 3);
        assert_eq!(p.selected, 0);
        p.move_selection(4, 10, 3);
        assert_eq!((p.selected, p.scroll), (4, 2));
        p.move_selection(100, 10, 3);
        assert_eq!((p.selected, p.scroll), (9, 7));
        p.move_selection(-8, 10, 3);
        assert_eq!((p.selected, p.scroll), (1, 1));
    }

    #[test]
    fn fuzzy_basics() {
        assert_eq!(fuzzy("", "anything"), Some((0, vec![])));
        assert!(fuzzy("xyz", "abc").is_none());
        assert!(fuzzy("abcd", "abc").is_none());
        let (_, pos) = fuzzy("mn", "src/main.rs").unwrap();
        assert_eq!(pos, vec![4, 7]);
        assert!(fuzzy("Main", "src/main.rs").is_none(), "smart case");
        assert!(fuzzy("main", "src/Main.rs").is_some());
        let (_, pos) = fuzzy("lib", "crates/clycody-lib/src/lib.rs").unwrap();
        assert_eq!(pos, vec![23, 24, 25], "prefers basename run");
    }

    #[test]
    fn ranking_prefers_basename_and_contiguity() {
        let files = [
            "docs/roadmap.md",
            "crates/clycody-core/src/buffer.rs",
            "src/buf.rs",
            "b/u/f/x.txt",
        ];
        let r = rank("buf", &files, 10);
        assert_eq!(r[0].index, 2);
        assert_eq!(r[1].index, 1);
        assert_eq!(r.last().unwrap().index, 3);
        assert!(r.iter().all(|x| x.index != 0));
        assert_eq!(rank("buf", &files, 1).len(), 1);
        let cmds = ["Split Editor Right", "Show All Commands", "File: Save"];
        assert_eq!(rank("ser", &cmds, 3)[0].index, 0);
        assert_eq!(
            rank("", &cmds, 3)
                .iter()
                .map(|r| r.index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn long_lists_rank_the_same() {
        let all: Vec<String> = (0..PARALLEL * 2)
            .map(|i| format!("src/part{}/view_{i}.rs", i % 7))
            .collect();
        let long = rank("view9", &all, 50);
        let scored = all.iter().enumerate().filter_map(|(index, c)| {
            let (score, positions) = fuzzy("view9", c)?;
            Some(Ranked {
                index,
                score,
                positions,
            })
        });
        assert_eq!(long, best(scored.collect(), 50));
    }
}
