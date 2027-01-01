//! The Git tab: changed files, their diffs, staging and commits.
//!
//! The app queues [`Request`]s in `git_out`; the UI loop runs them one after
//! another on a worker thread and hands the answers to [`App::git_event`].

use std::time::{Duration, Instant};

use clycody_git::{DiffOf, Event, FileChange, Kind, Request, Status};
use clycody_layout::{Action, Key, PaneId, Rect, TabContent};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::prompt::{LineInput, Purpose};

/// Status refresh while the tab is on screen, and otherwise (for the branch
/// and count on the status bar).
const POLL: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(10)];
/// Narrower tabs put the diff below the list.
const SIDE_BY_SIDE: u16 = 80;
/// Columns of a row's checkbox, which a click toggles.
pub(crate) const CHECKBOX: u16 = 5;
/// Columns of the branch name on the status bar.
const BRANCH_WIDTH: usize = 20;

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Heading of the staged (`true`) or other changes, with their number.
    Group(bool, usize),
    /// A file, by index in the status, and the group it is shown in.
    File(usize, bool),
}

impl Row {
    fn staged(self) -> bool {
        match self {
            Row::Group(staged, _) | Row::File(_, staged) => staged,
        }
    }
}

/// A button at the top of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitButton {
    /// Ask for a message and commit.
    Commit,
    /// Stage everything.
    StageAll,
    /// Read the status again.
    Refresh,
}

/// Buttons and their labels, left to right.
pub const BUTTONS: [(GitButton, &str); 3] = [
    (GitButton::Commit, " Commit "),
    (GitButton::StageAll, " Stage all "),
    (GitButton::Refresh, " Refresh "),
];

/// State of the Git tab.
#[derive(Debug, Default)]
pub struct GitState {
    /// Last status; `None` outside a repository.
    pub status: Option<Status>,
    /// The first answer arrived.
    pub loaded: bool,
    /// Why the status could not be read.
    pub error: Option<String>,
    /// Rows of the list.
    pub rows: Vec<Row>,
    /// Selected row.
    pub selected: usize,
    /// First row on screen.
    pub scroll: usize,
    reveal: bool,
    /// Diff on screen and the file it is of.
    pub diff: Option<(DiffOf, Vec<String>)>,
    /// First diff line on screen.
    pub diff_scroll: usize,
    /// The diff may be out of date.
    diff_stale: bool,
    diff_asked: bool,
    asked: Option<Instant>,
    waiting: bool,
    /// Commit message typed, kept until the commit is made.
    message: String,
}

/// Areas of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitLayout {
    /// Branch and buttons.
    pub top: Rect,
    /// Changed files.
    pub list: Rect,
    /// Line between list and diff.
    pub line: Rect,
    /// Diff of the selected file.
    pub diff: Rect,
    /// Keys.
    pub hint: Rect,
}

/// Divides a tab's body.
pub fn layout(body: Rect) -> GitLayout {
    let (top, rest) = body.take_top(body.h.min(1));
    let (rest, hint) = rest.take_bottom(u16::from(rest.h > 8));
    let (list, line, diff) = if body.w >= SIDE_BY_SIDE {
        let (list, right) = rest.take_left((rest.w * 2 / 5).clamp(30, 60));
        let (line, diff) = right.take_left(1);
        (list, line, diff)
    } else {
        let (list, below) = rest.take_top(rest.h.div_ceil(2));
        let (line, diff) = below.take_top(below.h.min(1));
        (list, line, diff)
    };
    GitLayout {
        top,
        list,
        line,
        diff,
        hint,
    }
}

/// Where the buttons are in the top row, right-aligned.
pub fn buttons(top: Rect) -> Vec<(GitButton, Rect, &'static str)> {
    let width = |l: &str| l.width() as u16 + 1;
    let total: u16 = BUTTONS.iter().map(|(_, l)| width(l)).sum();
    if top.w < total + 12 {
        return Vec::new();
    }
    let mut x = top.right() - total;
    let place = |&(button, label): &(GitButton, &'static str)| {
        let rect = Rect::new(x, top.y, width(label) - 1, 1);
        x += width(label);
        (button, rect, label)
    };
    BUTTONS.iter().map(place).collect()
}

fn rows_of(status: &Status) -> Vec<Row> {
    let mut out = Vec::new();
    for staged in [true, false] {
        let files: Vec<Row> = (0..status.files.len())
            .filter(|i| kind_in(&status.files[*i], staged).is_some())
            .map(|i| Row::File(i, staged))
            .collect();
        if !files.is_empty() {
            out.push(Row::Group(staged, files.len()));
            out.extend(files);
        }
    }
    out
}

/// Change of `file` in the staged or the other group.
pub fn kind_in(file: &FileChange, staged: bool) -> Option<Kind> {
    if staged { file.staged } else { file.unstaged }
}

impl GitState {
    fn file(&self, row: usize) -> Option<(&FileChange, bool)> {
        match *self.rows.get(row)? {
            Row::File(i, staged) => Some((self.status.as_ref()?.files.get(i)?, staged)),
            Row::Group(..) => None,
        }
    }

    fn wanted_diff(&self) -> Option<DiffOf> {
        let (file, staged) = self.file(self.selected)?;
        Some(DiffOf {
            path: file.path.clone(),
            from: file.from.clone().filter(|_| staged),
            staged,
            untracked: file.unstaged == Some(Kind::Untracked),
        })
    }

    fn set_status(&mut self, status: Option<Status>) {
        let place = |g: &Self, row: usize| {
            let (file, staged) = g.file(row)?;
            let above = (0..row).filter(|r| g.file(*r).is_some_and(|f| f.1 == staged));
            Some((file.path.clone(), staged, above.count()))
        };
        let before = place(self, self.selected);
        let fresh = self.rows.is_empty();
        self.rows = status.as_ref().map(rows_of).unwrap_or_default();
        self.status = status;
        let last = self.rows.len().saturating_sub(1);
        // At first, the first file rather than its heading.
        let kept = if fresh { 1 } else { self.selected };
        let same = before.and_then(|(path, staged, above)| {
            let group: Vec<usize> = (0..self.rows.len())
                .filter(|r| self.file(*r).is_some_and(|f| f.1 == staged))
                .collect();
            let is_it = |r: &&usize| self.file(**r).is_some_and(|f| f.0.path == path);
            // Gone from its group (just staged, say): the next one there.
            let next = group.get(above).or(group.last());
            group.iter().find(is_it).or(next).copied()
        });
        self.selected = same.unwrap_or(kept).min(last);
        self.diff_stale = true;
    }
}

impl App {
    fn git_visible(&self) -> bool {
        let mut tabs = self.ws.panes().filter_map(|p| p.active_tab());
        tabs.any(|t| t.content == TabContent::Git)
    }

    /// Whether the keyboard is in the Git tab.
    pub(crate) fn git_has_keys(&self) -> bool {
        self.focus == Focus::Editor && self.content_in(self.ws.focused()) == Some(TabContent::Git)
    }

    /// Queues a status refresh when one is due.
    pub fn git_tick(&mut self, now: Instant) {
        let every = POLL[usize::from(!self.git_visible())];
        let due = self
            .git
            .asked
            .is_none_or(|t| now.duration_since(t) >= every);
        if due && !self.git.waiting {
            self.git_refresh();
        }
    }

    /// Queues a status refresh.
    pub(crate) fn git_refresh(&mut self) {
        self.git.asked = Some(Instant::now());
        // Even if one is running: it may have missed what just changed.
        self.git.waiting = true;
        self.git_out.push(Request::Refresh);
    }

    /// Applies an answer from git.
    pub fn git_event(&mut self, ev: Event) {
        match ev {
            Event::Status(result) => {
                self.git.waiting = false;
                self.git.loaded = true;
                match result {
                    Ok(status) => {
                        self.git.error = None;
                        self.git.set_status(status);
                    }
                    Err(e) => {
                        self.git.set_status(None);
                        self.git.error = Some(e);
                    }
                }
            }
            Event::Committed(Ok(line)) => {
                self.git.message.clear();
                // "[main 1a2b3c4] subject"
                let subject = line.split_once("] ").map_or(line.as_str(), |l| l.1);
                self.info(format!("Committed: {subject}"));
            }
            // The message is still there when Commit is pressed again.
            Event::Committed(Err(e)) => self.warn(format!("Commit failed: {e}")),
            Event::Failed(e) => self.warn(format!("Git: {e}")),
            Event::Diff(of, text) => {
                self.git.diff_asked = false;
                let lines = text.lines().map(|l| l.replace('\t', "    ")).collect();
                if self.git.diff.as_ref().is_none_or(|(old, _)| *old != of) {
                    self.git.diff_scroll = 0;
                }
                self.git.diff = Some((of, lines));
            }
        }
    }

    /// Opens the Git tab, or goes back to the document from it.
    pub(crate) fn toggle_git(&mut self) {
        if self.git_has_keys() {
            return self.leave_tool();
        }
        self.remember_tab();
        let open = self.ws.tabs().find(|(_, t)| t.content == TabContent::Git);
        match open.map(|(p, t)| (p, t.id)) {
            Some((pane, tab)) => {
                self.ws.activate(pane, tab);
            }
            None => {
                self.ws.open(self.document_pane(), TabContent::Git);
            }
        }
        self.focus = Focus::Editor;
        self.git.reveal = true;
        self.git_refresh();
    }

    // ----- commands -------------------------------------------------------

    /// Stages or unstages what row `row` stands for.
    fn git_toggle_row(&mut self, row: usize) {
        let Some(row) = self.git.rows.get(row).copied() else {
            return;
        };
        let Some(status) = &self.git.status else {
            return;
        };
        let staged = row.staged();
        let files: Vec<&FileChange> = match row {
            Row::File(i, _) => status.files.get(i).into_iter().collect(),
            Row::Group(..) => {
                let all = status.files.iter();
                all.filter(|f| kind_in(f, staged).is_some()).collect()
            }
        };
        // A staged rename is two files to git.
        let from = files
            .iter()
            .filter_map(|f| f.from.as_ref().filter(|_| staged));
        let paths: Vec<String> = files.iter().map(|f| &f.path).chain(from).cloned().collect();
        if paths.is_empty() {
            return;
        }
        if staged {
            self.git_out.push(Request::Unstage(paths));
            return;
        }
        let unsaved = self.docs.values().filter(|b| b.is_dirty()).find_map(|b| {
            let rel = b.path()?.strip_prefix(&status.root).ok()?.to_str()?;
            paths.iter().find(|p| *p == rel).cloned()
        });
        self.git_out.push(Request::Stage(paths));
        if let Some(path) = unsaved {
            self.warn(format!("{path} has unsaved changes that are not staged"));
        }
    }

    fn git_toggle_group(&mut self, staged: bool) {
        let group = |r: &Row| matches!(r, Row::Group(s, _) if *s == staged);
        if let Some(row) = self.git.rows.iter().position(group) {
            self.git_toggle_row(row);
        }
    }

    /// Asks for the commit message.
    pub(crate) fn ask_commit(&mut self) {
        let Some(status) = &self.git.status else {
            return self.info("Not a Git repository");
        };
        let staged = status.files.iter().filter(|f| f.staged.is_some()).count();
        if staged == 0 {
            return self.info("Nothing staged: Space stages a file, A stages all");
        }
        let plural = if staged == 1 { "" } else { "s" };
        let title = format!(" Commit {staged} file{plural} to {} ", status.branch);
        let text = self.git.message.clone();
        let input = LineInput::new(text.clone(), text.len());
        self.open_prompt(
            Purpose::Commit,
            title,
            Some(input),
            "Enter: commit · Esc: cancel",
        );
    }

    /// Queues the commit.
    pub(crate) fn commit(&mut self, message: &str) -> Result<(), String> {
        let message = message.trim();
        if message.is_empty() {
            return Err("type a message".into());
        }
        self.git.message = message.to_string();
        self.git_out.push(Request::Commit(message.to_string()));
        self.info("Committing…");
        Ok(())
    }

    fn git_open(&mut self, row: usize) {
        let Some((file, _)) = self.git.file(row) else {
            return;
        };
        let Some(status) = &self.git.status else {
            return;
        };
        let path = status.root.join(&file.path);
        if !path.is_file() {
            return self.info("The file no longer exists");
        }
        if let Err(e) = self.open_path(&path) {
            self.warn(e);
        }
    }

    fn git_press(&mut self, button: GitButton) {
        match button {
            GitButton::Commit => self.ask_commit(),
            GitButton::StageAll => self.git_toggle_group(false),
            GitButton::Refresh => self.git_refresh(),
        }
    }

    // ----- input ----------------------------------------------------------

    fn git_select(&mut self, row: usize) {
        self.git.selected = row.min(self.git.rows.len().saturating_sub(1));
        self.git.reveal = true;
    }

    /// A key in the Git tab that no shortcut took.
    pub(crate) fn git_key(&mut self, key: KeyInput) {
        let g = &mut self.git;
        let page = g.diff_page(self.frame.pane(self.ws.focused()).map(|p| p.body));
        let selected = g.selected;
        match key.chord.key {
            Key::Up => self.git_select(selected.saturating_sub(1)),
            Key::Down => self.git_select(selected + 1),
            Key::Home => self.git_select(0),
            Key::End => self.git_select(usize::MAX),
            Key::PageUp => g.diff_scroll = g.diff_scroll.saturating_sub(page),
            Key::PageDown => g.diff_scroll += page,
            Key::Enter => self.git_open(selected),
            Key::Esc => self.leave_tool(),
            Key::Char(' ') => self.git_toggle_row(selected),
            Key::Char('a') => self.git_toggle_group(false),
            Key::Char('u') => self.git_toggle_group(true),
            Key::Char('c') => self.run(Action::GitCommit),
            Key::Char('r') => self.git_refresh(),
            _ => {}
        }
    }

    /// A left click in the tab in `pane`.
    pub(crate) fn git_click(&mut self, pane: PaneId, col: u16, row: u16) {
        let l = layout(self.body_of(pane));
        let button = buttons(l.top).into_iter().find(|b| b.1.contains(col, row));
        if let Some((button, ..)) = button {
            return self.git_press(button);
        }
        if !l.list.contains(col, row) {
            return;
        }
        let i = self.git.scroll + (row - l.list.y) as usize;
        if i >= self.git.rows.len() {
            return;
        }
        let clicks = self.click_count(col, row);
        self.git_select(i);
        if col < l.list.x + CHECKBOX {
            self.git_toggle_row(i);
        } else if clicks == 2 {
            self.git_open(i);
        }
    }

    /// The wheel over the tab in `pane`.
    pub(crate) fn git_wheel(&mut self, pane: PaneId, col: u16, row: u16, n: isize) {
        let l = layout(self.body_of(pane));
        let g = &mut self.git;
        if l.diff.contains(col, row) {
            g.diff_scroll = g.diff_scroll.saturating_add_signed(n);
        } else if l.list.contains(col, row) {
            g.scroll = g.scroll.saturating_add_signed(n);
        }
    }

    // ----- frame ----------------------------------------------------------

    /// Clamps the scroll positions and asks for the diff to show.
    pub(crate) fn prepare_git(&mut self) {
        let pane = self
            .ws
            .panes()
            .find(|p| p.active_tab().is_some_and(|t| t.content == TabContent::Git));
        let Some(pane) = pane.map(|p| p.id) else {
            return;
        };
        let l = layout(self.body_of(pane));
        let g = &mut self.git;
        let (rows, page) = (g.rows.len(), l.list.h as usize);
        if std::mem::take(&mut g.reveal) {
            let top = (g.selected + 1).saturating_sub(page);
            // The first file brings its heading along.
            let bottom = if g.selected <= 1 { 0 } else { g.selected };
            g.scroll = g.scroll.clamp(top.min(bottom), bottom);
        }
        g.scroll = g.scroll.min(rows.saturating_sub(page));
        let wanted = g.wanted_diff();
        let shown = g.diff.as_ref().map(|(of, _)| of);
        if wanted.is_none() {
            g.diff = None;
        } else if !g.diff_asked && (g.diff_stale || shown != wanted.as_ref()) {
            g.diff_asked = true;
            g.diff_stale = false;
            self.git_out.extend(wanted.map(Request::Diff));
        }
        let g = &mut self.git;
        let lines = g.diff.as_ref().map_or(0, |(_, d)| d.len());
        g.diff_scroll = g.diff_scroll.min(lines.saturating_sub(l.diff.h as usize));
    }

    /// Label of the status-bar button: branch and number of changed files.
    pub(crate) fn git_label(&self) -> String {
        match &self.git.status {
            Some(s) => {
                let branch = crate::sessions::shorten(&s.branch, BRANCH_WIDTH);
                match s.files.len() {
                    0 => format!(" ± {branch} "),
                    n => format!(" ± {branch} {n} "),
                }
            }
            None => " ± Git ".into(),
        }
    }
}

impl GitState {
    /// Diff lines on screen.
    fn diff_page(&self, body: Option<Rect>) -> usize {
        body.map_or(1, |b| layout(b).diff.h.max(1) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_fit_any_size() {
        for w in [0, 5, 40, 79, 80, 200] {
            for h in [0, 1, 2, 9, 40] {
                let body = Rect::new(3, 2, w, h);
                let l = layout(body);
                for r in [l.top, l.list, l.line, l.diff, l.hint] {
                    assert!(r.right() <= body.right() && r.bottom() <= body.bottom());
                }
                for (_, r, _) in buttons(l.top) {
                    assert!(r.x >= body.x + 12 && r.right() <= body.right());
                }
            }
        }
    }
}
