//! Markdown preview tabs: opening and closing them, keeping their rendering
//! up to date, following the editor's scroll, and clicking links.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clycody_core::{DocId, DocVersion};
use clycody_layout::{Axis, Key, PaneId, Rect, TabContent, TabId};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::markdown::{self, CodeBlock, MdLine, Rendered};
use crate::runcode::Script;

/// Documents with more lines re-render only once typing pauses.
const RENDER_DEBOUNCE_LINES: usize = 1000;
/// Pause before re-rendering a large document.
pub(crate) const RENDER_DEBOUNCE: Duration = Duration::from_millis(150);

/// Cells that an arrow key scrolls sideways.
const SIDE_STEP: isize = 4;

/// A button in the heading of a block of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeButton {
    /// Run it in a terminal.
    Run,
    /// Copy it.
    Copy,
}

/// Buttons of `code` in a preview with `width` cells of text, and their cells.
pub(crate) fn code_buttons(
    width: u16,
    code: &CodeBlock,
) -> Vec<(CodeButton, std::ops::Range<usize>, &'static str)> {
    let run = Script::of(code).map(|_| (CodeButton::Run, " Run "));
    let mut end = width as usize;
    let mut out = Vec::new();
    for (button, label) in [(CodeButton::Copy, " Copy ")].into_iter().chain(run) {
        let start = end.saturating_sub(label.len());
        out.push((button, start..end, label));
        end = start.saturating_sub(1);
    }
    out
}

/// State of one preview tab.
#[derive(Debug, Clone, Default)]
pub struct Preview {
    /// First visible rendered line.
    pub scroll: usize,
    /// Cells hidden on the left.
    pub col: usize,
    /// Rendering, and the document version and width it was made for.
    pub cache: Option<(DocVersion, u16, Rendered)>,
    /// When the rendering went out of date (large documents only).
    pub(crate) stale_since: Option<Instant>,
    /// Block, by version and line, that was to be run without being all on
    /// screen: the next time it is.
    asked: Option<(DocVersion, usize)>,
    /// Selected text: anchor and head as `(rendered line, cell)`.
    pub sel: Option<((usize, usize), (usize, usize))>,
    /// A press that has not moved yet: a release there follows a link.
    pub(crate) pressed: Option<(usize, usize)>,
}

/// Cell ranges of one line covered by a selection, as `(row, first, end)`.
pub fn selected_cells(sel: ((usize, usize), (usize, usize)), row: usize) -> Option<(usize, usize)> {
    let (a, b) = if sel.0 <= sel.1 {
        (sel.0, sel.1)
    } else {
        (sel.1, sel.0)
    };
    if row < a.0 || row > b.0 || a == b {
        return None;
    }
    let first = if row == a.0 { a.1 } else { 0 };
    let end = if row == b.0 { b.1 } else { usize::MAX };
    (first < end).then_some((first, end))
}

/// Text of `line` between display cells `first..end`.
fn cells(line: &str, first: usize, end: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for c in line.chars() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if col >= first && col < end {
            out.push(c);
        }
        col += w;
    }
    out
}

/// `text` without its first `n` cells. Half a wide character is a blank.
pub(crate) fn skip_cells(text: &str, n: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for c in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if col >= n {
            out.push(c);
        } else if col + w > n {
            out.push_str(&" ".repeat(col + w - n));
        }
        col += w;
    }
    out
}

/// Cells `first..end` of the word around cell `col` of `line`.
fn word_cells(line: &str, col: usize) -> (usize, usize) {
    let chars: Vec<(usize, char)> = {
        let mut at = 0;
        line.chars()
            .map(|c| {
                let x = at;
                at += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
                (x, c)
            })
            .collect()
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let Some(i) = chars.iter().rposition(|(x, _)| *x <= col) else {
        return (col, col);
    };
    if !word(chars[i].1) {
        return (chars[i].0, chars[i].0 + 1);
    }
    let mut a = i;
    while a > 0 && word(chars[a - 1].1) {
        a -= 1;
    }
    let mut b = i;
    while b + 1 < chars.len() && word(chars[b + 1].1) {
        b += 1;
    }
    let end = chars.get(b + 1).map_or_else(
        || {
            line.chars()
                .map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0))
                .sum()
        },
        |(x, _)| *x,
    );
    (chars[a].0, end)
}

impl Preview {
    /// Whether all of `code` is on a screen of `height` lines.
    fn shows(&self, code: &CodeBlock, height: usize) -> bool {
        let Some((_, width, r)) = &self.cache else {
            return false;
        };
        let rows = code.row..code.row + 1 + code.code.split('\n').count();
        let fits = |l: &MdLine| l.text().trim_end().width() <= *width as usize;
        self.col == 0
            && self.scroll <= rows.start
            && rows.end <= self.scroll + height
            && r.lines[rows].iter().all(fits)
    }

    /// The current rendering, if any.
    pub fn rendered(&self) -> Option<&Rendered> {
        self.cache.as_ref().map(|(_, _, r)| r)
    }
}

/// Whether `path` is a Markdown file.
pub fn is_markdown(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdown" | "mkd"
        )
    })
}

impl App {
    /// The previewed document of `tab`, if it is a preview.
    pub fn preview_doc(&self, tab: TabId) -> Option<DocId> {
        self.ws
            .tabs()
            .find(|(_, t)| t.id == tab)
            .and_then(|(_, t)| match t.content {
                TabContent::Preview(d) => Some(d),
                _ => None,
            })
    }

    /// `(pane, tab, doc)` of the focused pane's active tab when it is a preview.
    pub fn active_preview(&self) -> Option<(PaneId, TabId, DocId)> {
        let tab = self.ws.active_tab()?;
        match tab.content {
            TabContent::Preview(d) => Some((self.ws.focused(), tab.id, d)),
            _ => None,
        }
    }

    fn preview_tabs(&self, doc: DocId) -> Vec<(PaneId, TabId)> {
        self.ws
            .tabs()
            .filter(|(_, t)| t.content == TabContent::Preview(doc))
            .map(|(p, t)| (p, t.id))
            .collect()
    }

    /// Opens the active document's preview: beside it (toggling it off when
    /// one is already open) or in its place (back and forth).
    pub(crate) fn toggle_preview(&mut self, side: bool) {
        if let Some((pane, _, doc)) = self.active_preview() {
            // From a preview: back to the source.
            match self.ws.find_in_pane(pane, TabContent::Document(doc)) {
                Some(tab) => {
                    self.ws.activate(pane, tab);
                }
                None => {
                    self.ws.open(pane, TabContent::Document(doc));
                }
            }
            self.focus = Focus::Editor;
            return;
        }
        let Some((pane, _, doc)) = self.active_editor() else {
            self.info("Open a Markdown file first");
            return;
        };
        if !self
            .docs
            .get(&doc)
            .and_then(|b| b.path())
            .is_some_and(is_markdown)
        {
            self.info("Not a Markdown file");
            return;
        }
        if !side {
            if let Some(tab) = self.ws.open(pane, TabContent::Preview(doc)) {
                self.previews.entry(tab).or_default();
            }
            return;
        }
        let open = self.preview_tabs(doc);
        if !open.is_empty() {
            for (p, t) in open {
                self.ws.close(p, t);
                self.previews.remove(&t);
            }
            self.ws.focus(pane);
            return;
        }
        // The split shows the same tab; swap it for the preview.
        let new = self.ws.split_focused(Axis::Vertical);
        let copy = self.ws.active_tab().map(|t| t.id);
        if let Some(tab) = self.ws.open(new, TabContent::Preview(doc)) {
            self.previews.entry(tab).or_default();
        }
        if let Some(copy) = copy {
            self.ws.close(new, copy);
        }
        self.ws.focus(pane);
        self.focus = Focus::Editor;
    }

    /// Reader mode: shows the active Markdown document's preview in place,
    /// full width (explorer hidden). Returns false if it is not Markdown.
    pub fn read_mode(&mut self) -> bool {
        let Some((pane, _, doc)) = self.active_editor() else {
            return false;
        };
        if !self
            .docs
            .get(&doc)
            .and_then(|b| b.path())
            .is_some_and(is_markdown)
        {
            return false;
        }
        if let Some(tab) = self.ws.open(pane, TabContent::Preview(doc)) {
            self.previews.entry(tab).or_default();
        }
        self.ws.left.open = false;
        self.focus = Focus::Editor;
        true
    }

    /// Closes the previews of `doc` (its last editor tab went away).
    pub(crate) fn close_previews(&mut self, doc: DocId) {
        for (p, t) in self.preview_tabs(doc) {
            self.ws.close(p, t);
            self.previews.remove(&t);
        }
    }

    /// Renders visible previews and follows the editor's scroll. `pane_rects`
    /// are this frame's pane bodies.
    pub(crate) fn prepare_previews(&mut self, bodies: &[(PaneId, Rect)]) {
        for &(pane, body) in bodies {
            let Some(tab) = self
                .ws
                .pane(pane)
                .and_then(|p| p.active_tab())
                .map(|t| t.id)
            else {
                continue;
            };
            let Some(doc) = self.preview_doc(tab) else {
                continue;
            };
            let Some(buf) = self.docs.get(&doc) else {
                continue;
            };
            let version = buf.version();
            let width = body.w.saturating_sub(2);
            let p = self.previews.entry(tab).or_default();
            if !matches!(&p.cache, Some((v, w, _)) if *v == version && *w == width) {
                // Large documents keep the old rendering while typing goes on
                // (a resize re-renders at once).
                let wait = buf.len_lines() > RENDER_DEBOUNCE_LINES
                    && matches!(&p.cache, Some((_, w, _)) if *w == width);
                let since = *p.stale_since.get_or_insert_with(Instant::now);
                if !wait || since.elapsed() >= RENDER_DEBOUNCE {
                    // Another width moves every line: the selection would be wrong.
                    if p.cache.as_ref().is_some_and(|(_, w, _)| *w != width) {
                        p.sel = None;
                    }
                    p.cache = Some((
                        version,
                        width,
                        markdown::render(&buf.text(), width as usize),
                    ));
                    p.stale_since = None;
                }
            }
            // Follow an editor of the same document shown in another pane,
            // unless the preview itself has focus.
            let focused = self.ws.focused() == pane && self.focus == Focus::Editor;
            let editor_top = self
                .ws
                .panes()
                .filter(|p| p.id != pane)
                .filter_map(|p| p.active_tab())
                .find(|t| t.content == TabContent::Document(doc))
                .and_then(|t| self.views.get(&t.id))
                .map(|v| v.scroll_line);
            let p = self.previews.get_mut(&tab).expect("inserted above");
            let (lines, widest) = p.rendered().map_or((0, 0), |r| (r.lines.len(), r.width));
            p.col = p.col.min(widest.saturating_sub(width as usize));
            // The last row is for the horizontal scrollbar.
            let mut body = body;
            if widest > width as usize && body.h > 4 {
                body.h -= 1;
                if let Some(pl) = self.frame.panes.iter_mut().find(|p| p.pane == pane) {
                    pl.body = body;
                }
            }
            if let (false, Some(top), Some(r)) = (focused, editor_top, p.rendered()) {
                p.scroll = r.row_of_source(top);
            }
            p.scroll = p.scroll.min(lines.saturating_sub(body.h as usize));
        }
    }

    /// When a large document's preview is due for re-rendering.
    pub(crate) fn preview_deadline(&self) -> Option<Instant> {
        self.previews
            .values()
            .filter_map(|p| p.stale_since)
            .min()
            .map(|t| t + RENDER_DEBOUNCE)
    }

    /// Scrolls preview `tab` by `n` lines.
    pub(crate) fn scroll_preview(&mut self, tab: TabId, n: isize) {
        if let Some(p) = self.previews.get_mut(&tab) {
            let lines = p.rendered().map_or(0, |r| r.lines.len());
            p.scroll = p
                .scroll
                .saturating_add_signed(n)
                .min(lines.saturating_sub(1));
        }
    }

    /// Scrolls preview `tab` sideways by `n` cells.
    fn shift_preview(&mut self, tab: TabId, n: isize) {
        if let Some(p) = self.previews.get_mut(&tab) {
            // Kept inside the text when the frame is prepared.
            p.col = p.col.saturating_add_signed(n);
        }
    }

    /// Keys on a focused preview: scrolling.
    pub(crate) fn preview_key(&mut self, tab: TabId, key: KeyInput, page: usize) {
        let page = page.max(1) as isize;
        if key.chord.key == Key::Esc {
            if let Some(p) = self.previews.get_mut(&tab) {
                p.sel = None;
            }
            return;
        }
        let n = match key.chord.key {
            Key::Left | Key::Char('h') => return self.shift_preview(tab, -SIDE_STEP),
            Key::Right | Key::Char('l') => return self.shift_preview(tab, SIDE_STEP),
            Key::Up | Key::Char('k') => -1,
            Key::Down | Key::Char('j') => 1,
            Key::PageUp => -page,
            Key::PageDown | Key::Char(' ') => page,
            Key::Home => isize::MIN / 2,
            Key::End => isize::MAX / 2,
            _ => return,
        };
        self.scroll_preview(tab, n);
    }

    /// Button pressed on a preview at body-relative `(col, row)`; `clicks`
    /// counts quick repeats (2 selects a word, 3 a line).
    pub(crate) fn press_preview(&mut self, tab: TabId, col: usize, row: usize, clicks: u8) {
        let Some(p) = self.previews.get_mut(&tab) else {
            return;
        };
        let col = p.col + col;
        let at = (p.scroll + row, col);
        let text = p
            .rendered()
            .and_then(|r| r.lines.get(at.0))
            .map(|l| l.text())
            .unwrap_or_default();
        p.pressed = None;
        p.sel = match clicks {
            2 => {
                let (a, b) = word_cells(&text, col);
                Some(((at.0, a), (at.0, b)))
            }
            3 => Some(((at.0, 0), (at.0 + 1, 0))),
            _ => {
                p.pressed = Some(at);
                Some((at, at))
            }
        };
    }

    /// Pointer dragged to body-relative `(col, row)` (may be outside the body,
    /// which scrolls).
    pub(crate) fn drag_preview(&mut self, tab: TabId, col: usize, row: isize, height: usize) {
        let Some(p) = self.previews.get_mut(&tab) else {
            return;
        };
        let lines = p.rendered().map_or(0, |r| r.lines.len());
        if row < 0 {
            p.scroll = p.scroll.saturating_sub(1);
        } else if row as usize >= height {
            p.scroll = (p.scroll + 1).min(lines.saturating_sub(height));
        }
        let row = (row.max(0) as usize).min(height.saturating_sub(1));
        let head = ((p.scroll + row).min(lines), p.col + col);
        if let Some((anchor, _)) = p.sel {
            if p.pressed != Some(head) {
                p.pressed = None;
            }
            p.sel = Some((anchor, head));
        }
    }

    /// Button released: a press that did not move follows the link there.
    pub(crate) fn release_preview(&mut self, tab: TabId, doc: DocId) {
        let Some(p) = self.previews.get_mut(&tab) else {
            return;
        };
        if let Some((row, col)) = p.pressed.take() {
            p.sel = None;
            let scroll = p.scroll;
            // The buttons do not scroll sideways with the text.
            let button = p.cache.as_ref().and_then(|(_, width, r)| {
                let at = col.checked_sub(p.col)?;
                let code = r.code.iter().find(|c| c.row == row)?;
                let mut all = code_buttons(*width, code).into_iter();
                let (button, ..) = all.find(|(_, cells, _)| cells.contains(&at))?;
                Some((button, code.clone()))
            });
            match button {
                Some((CodeButton::Copy, code)) => return self.copy_code(code),
                Some((CodeButton::Run, code)) => return self.run_code(tab, &code),
                None => {}
            }
            self.click_preview(tab, doc, col, row - scroll);
        }
    }

    fn copy_code(&mut self, code: CodeBlock) {
        let n = code.code.lines().count();
        self.copy_text(code.code);
        let s = if n == 1 { "" } else { "s" };
        self.info(format!("Copied {n} line{s} of code"));
    }

    /// Runs `code`. Documents come from anywhere, so one that is not all on
    /// screen has to be asked for twice.
    fn run_code(&mut self, tab: TabId, code: &CodeBlock) {
        let Some(script) = Script::of(code) else {
            return;
        };
        let pane = self.ws.tabs().find(|(_, t)| t.id == tab).map(|(p, _)| p);
        let height = pane
            .and_then(|p| self.frame.pane(p))
            .map_or(0, |p| p.body.h);
        if let Some(p) = self.previews.get_mut(&tab) {
            let asked = p.cache.as_ref().map(|(version, ..)| (*version, code.row));
            if !p.shows(code, height as usize) && p.asked != asked {
                p.asked = asked;
                return self.warn("Part of this code is out of view — Run again to confirm");
            }
            p.asked = None;
        }
        self.run_script(&script);
    }

    /// Selected text of the active preview, lines joined with `\n`.
    pub fn preview_selection(&self, tab: TabId) -> Option<String> {
        let p = self.previews.get(&tab)?;
        let sel = p.sel?;
        let r = p.rendered()?;
        let rows: Vec<String> = r
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let (a, b) = selected_cells(sel, i)?;
                Some(cells(&l.text(), a, b).trim_end().to_string())
            })
            .collect();
        let text = rows.join("\n");
        (!text.is_empty()).then_some(text)
    }

    /// Copies the active preview's selection. Returns false without one.
    pub(crate) fn copy_preview(&mut self, tab: TabId) -> bool {
        let Some(text) = self.preview_selection(tab) else {
            self.info("Select text to copy (drag, double-click, Ctrl+A)");
            return false;
        };
        let lines = text.lines().count();
        self.copy_text(text);
        self.info(format!(
            "Copied {lines} line{}",
            if lines == 1 { "" } else { "s" }
        ));
        true
    }

    /// Selects the whole rendered document.
    pub(crate) fn select_all_preview(&mut self, tab: TabId) {
        if let Some(p) = self.previews.get_mut(&tab) {
            let lines = p.rendered().map_or(0, |r| r.lines.len());
            p.sel = Some(((0, 0), (lines, 0)));
        }
    }

    /// Follows the link under the preview cell `(col, row)` (body-relative).
    pub(crate) fn click_preview(&mut self, tab: TabId, doc: DocId, col: usize, row: usize) {
        let Some(p) = self.previews.get(&tab) else {
            return;
        };
        let Some(target) = p.rendered().and_then(|r| r.link_at(p.scroll + row, col)) else {
            return;
        };
        let target = target.to_string();
        if let Some(anchor) = target.strip_prefix('#') {
            let line = p.rendered().and_then(|r| r.anchor(anchor));
            match line {
                Some(line) => {
                    if let Some(p) = self.previews.get_mut(&tab) {
                        p.scroll = line;
                    }
                }
                None => self.info(format!("No heading #{anchor}")),
            }
            return;
        }
        if target.contains("://") || target.starts_with("mailto:") {
            self.open_url(&target);
            return;
        }
        // A relative file, maybe with an anchor.
        let (file, _) = target.split_once('#').unwrap_or((&target, ""));
        let base = self
            .docs
            .get(&doc)
            .and_then(|b| b.path())
            .and_then(Path::parent)
            .map_or_else(|| self.root.clone(), Path::to_path_buf);
        let path: PathBuf = base.join(file);
        if let Err(e) = self.open_path(&path) {
            self.warn(e);
        }
    }

    /// Opens `url` with the system opener, or copies it.
    fn open_url(&mut self, url: &str) {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let spawned = std::process::Command::new(opener)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if spawned.is_ok() {
            self.info(format!("Opening {url}"));
        } else {
            self.copy_text(url.to_string());
            self.info(format!("Copied {url}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_extensions() {
        assert!(is_markdown(Path::new("README.md")));
        assert!(is_markdown(Path::new("a/b.MARKDOWN")));
        assert!(!is_markdown(Path::new("main.rs")));
        assert!(!is_markdown(Path::new("md")));
    }
}
