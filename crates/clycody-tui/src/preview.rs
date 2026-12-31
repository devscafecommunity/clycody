//! Markdown preview tabs: opening and closing them, keeping their rendering
//! up to date, following the editor's scroll, and clicking links.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clycody_core::{DocId, DocVersion};
use clycody_layout::{Axis, Key, PaneId, Rect, TabContent, TabId};

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::markdown::{self, Rendered};

/// Documents with more lines re-render only once typing pauses.
const RENDER_DEBOUNCE_LINES: usize = 1000;
/// Pause before re-rendering a large document.
pub(crate) const RENDER_DEBOUNCE: Duration = Duration::from_millis(150);

/// State of one preview tab.
#[derive(Debug, Clone, Default)]
pub struct Preview {
    /// First visible rendered line.
    pub scroll: usize,
    /// Rendering, and the document version and width it was made for.
    pub cache: Option<(DocVersion, u16, Rendered)>,
    /// When the rendering went out of date (large documents only).
    pub(crate) stale_since: Option<Instant>,
}

impl Preview {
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
                TabContent::Document(_) => None,
            })
    }

    /// `(pane, tab, doc)` of the focused pane's active tab when it is a preview.
    pub fn active_preview(&self) -> Option<(PaneId, TabId, DocId)> {
        let tab = self.ws.active_tab()?;
        match tab.content {
            TabContent::Preview(d) => Some((self.ws.focused(), tab.id, d)),
            TabContent::Document(_) => None,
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
            let lines = p.rendered().map_or(0, |r| r.lines.len());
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

    /// Keys on a focused preview: scrolling.
    pub(crate) fn preview_key(&mut self, tab: TabId, key: KeyInput, page: usize) {
        let page = page.max(1) as isize;
        let n = match key.chord.key {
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
