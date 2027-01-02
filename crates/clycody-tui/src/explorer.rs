//! File explorer: a lazily-expanded tree flattened into visible rows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::walk::list_dir;
use crate::watch::{Folders, Stamp};

/// One visible row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Absolute path.
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Nesting depth (root children are 0).
    pub depth: usize,
    /// Directory?
    pub is_dir: bool,
    /// Expanded (directories only).
    pub expanded: bool,
    /// Ignored by Git, or inside a folder that is.
    pub ignored: bool,
}

/// Explorer state.
#[derive(Debug, Clone, Default)]
pub struct Explorer {
    /// Workspace root.
    pub root: PathBuf,
    /// Visible rows.
    pub rows: Vec<Node>,
    /// Highlighted row.
    pub selected: usize,
    /// First visible row.
    pub scroll: usize,
    /// Leave out what Git ignores.
    hide_ignored: bool,
    /// Selection and height last brought into view.
    followed: Option<(usize, usize)>,
    /// Folders read, as they were then.
    stamps: HashMap<PathBuf, Stamp>,
    /// The open folders are not those last given to watch.
    unwatched: bool,
}

impl Explorer {
    /// Explorer showing `root`'s children.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let mut e = Self {
            root: root.into(),
            ..Default::default()
        };
        e.refresh();
        e
    }

    /// Re-reads the tree. Open folders stay open, and the highlight and the
    /// rows on screen stay where they were.
    pub fn refresh(&mut self) {
        let path = |i: usize| self.rows.get(i).map(|n| n.path.clone());
        let (selected, top) = (path(self.selected), path(self.scroll));
        let expanded: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|n| n.expanded)
            .map(|n| n.path.clone())
            .collect();
        self.stamps.clear();
        let root = self.root.clone();
        self.rows = self.children(&root, 0, false);
        let mut i = 0;
        while i < self.rows.len() {
            if self.rows[i].is_dir && expanded.contains(&self.rows[i].path) {
                self.expand(i);
            }
            i += 1;
        }
        let find = |path: Option<PathBuf>| {
            let path = path?;
            self.rows.iter().position(|n| n.path == path)
        };
        let (at, top) = (find(selected), find(top));
        let at = at.unwrap_or(self.selected);
        let at = at.min(self.rows.len().saturating_sub(1));
        // The same row further down is no reason to bring it into view.
        if let Some((row, _)) = self.followed.as_mut().filter(|f| f.0 == self.selected) {
            *row = at;
        }
        self.selected = at;
        // At the top, something new above the first row is to be seen.
        if let Some(top) = top.filter(|_| self.scroll > 0) {
            self.scroll = top;
        }
    }

    /// The open folders, if they are others than the last time.
    pub fn to_watch(&mut self) -> Option<Folders> {
        if !std::mem::take(&mut self.unwatched) {
            return None;
        }
        let open = self.rows.iter().filter(|n| n.expanded).map(|n| &n.path);
        let stamp = |p: &PathBuf| Some((p.clone(), *self.stamps.get(p)?));
        Some(
            std::iter::once(&self.root)
                .chain(open)
                .filter_map(stamp)
                .collect(),
        )
    }

    /// Shows or hides what Git ignores.
    pub fn set_hide_ignored(&mut self, hide: bool) {
        if self.hide_ignored != hide {
            self.hide_ignored = hide;
            self.refresh();
        }
    }

    fn children(&mut self, dir: &Path, depth: usize, ignored: bool) -> Vec<Node> {
        self.stamps.insert(dir.to_path_buf(), Stamp::of(dir));
        self.unwatched = true;
        let entries = list_dir(dir, self.hide_ignored).into_iter();
        let node = |e: crate::walk::Entry| Node {
            path: e.path,
            name: e.name,
            depth,
            is_dir: e.is_dir,
            expanded: false,
            ignored: ignored || e.ignored,
        };
        entries.map(node).collect()
    }

    /// Follows a renamed path, keeping its folders expanded.
    pub fn path_moved(&mut self, old: &Path, new: &Path) {
        for row in &mut self.rows {
            if let Some(path) = crate::files::moved(&row.path, old, new) {
                row.path = path;
            }
        }
        self.refresh();
    }

    /// Expands the directory at `row`.
    pub fn expand(&mut self, row: usize) {
        let Some(n) = self.rows.get(row) else { return };
        if !n.is_dir || n.expanded {
            return;
        }
        let (path, depth, ignored) = (n.path.clone(), n.depth + 1, n.ignored);
        let kids = self.children(&path, depth, ignored);
        self.rows[row].expanded = true;
        self.rows.splice(row + 1..row + 1, kids);
    }

    /// Collapses the directory at `row`.
    pub fn collapse(&mut self, row: usize) {
        let Some(n) = self.rows.get(row) else { return };
        if !n.expanded {
            return;
        }
        let depth = n.depth;
        let end = self.rows[row + 1..]
            .iter()
            .position(|r| r.depth <= depth)
            .map_or(self.rows.len(), |p| row + 1 + p);
        self.rows.drain(row + 1..end);
        self.rows[row].expanded = false;
        self.unwatched = true;
        if self.selected > row && self.selected < end {
            self.selected = row;
        } else if self.selected >= end {
            self.selected -= end - row - 1;
        }
    }

    /// Toggles the directory at `row`.
    pub fn toggle(&mut self, row: usize) {
        match self.rows.get(row) {
            Some(n) if n.expanded => self.collapse(row),
            Some(_) => self.expand(row),
            None => {}
        }
    }

    /// Row of the parent directory of `row`.
    pub fn parent_of(&self, row: usize) -> Option<usize> {
        let depth = self.rows.get(row)?.depth;
        (0..row).rev().find(|&i| self.rows[i].depth + 1 == depth)
    }

    /// Moves the highlight by `delta`.
    pub fn move_selection(&mut self, delta: isize) {
        if !self.rows.is_empty() {
            self.selected =
                (self.selected as isize + delta).clamp(0, self.rows.len() as isize - 1) as usize;
        }
    }

    /// Brings the highlight into view when it moved; otherwise the wheel and
    /// the scrollbar may leave it behind.
    pub fn follow(&mut self, height: usize) {
        let now = Some((self.selected, height));
        if self.followed != now {
            self.followed = now;
            self.ensure_visible(height);
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
    }

    /// Keeps the highlight inside a `height`-row window.
    pub fn ensure_visible(&mut self, height: usize) {
        let h = height.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + h {
            self.scroll = self.selected + 1 - h;
        }
    }

    /// Expands ancestors of `path` and highlights it.
    pub fn reveal(&mut self, path: &Path) {
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return;
        };
        let mut cur = self.root.clone();
        let comps: Vec<_> = rel.components().collect();
        for (i, c) in comps.iter().enumerate() {
            cur.push(c);
            let Some(row) = self.rows.iter().position(|n| n.path == cur) else {
                return;
            };
            if i + 1 < comps.len() {
                self.expand(row);
            } else {
                self.selected = row;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("clycody-explorer-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src/nested")).unwrap();
        fs::create_dir_all(d.join("target")).unwrap();
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::write(d.join(".gitignore"), "target/\n").unwrap();
        fs::write(d.join("README.md"), "").unwrap();
        fs::write(d.join("b.txt"), "").unwrap();
        fs::write(d.join("src/main.rs"), "").unwrap();
        fs::write(d.join("src/nested/deep.rs"), "").unwrap();
        fs::write(d.join("target/out"), "").unwrap();
        d
    }

    fn names(e: &Explorer) -> Vec<String> {
        e.rows
            .iter()
            .map(|n| format!("{}{}", "  ".repeat(n.depth), n.name))
            .collect()
    }

    #[test]
    fn listing_and_expansion() {
        let d = fixture("tree");
        let mut e = Explorer::new(&d);
        assert_eq!(
            names(&e),
            vec!["src", "target", ".gitignore", "b.txt", "README.md"]
        );
        e.expand(0);
        assert_eq!(
            names(&e),
            vec![
                "src",
                "  nested",
                "  main.rs",
                "target",
                ".gitignore",
                "b.txt",
                "README.md"
            ]
        );
        e.expand(1);
        assert_eq!(e.rows[2].name, "deep.rs");
        assert_eq!(e.parent_of(2), Some(1));
        assert_eq!(e.parent_of(0), None);
        e.selected = 4;
        assert_eq!(e.rows[4].name, "target");
        e.collapse(0);
        assert_eq!(
            names(&e),
            vec!["src", "target", ".gitignore", "b.txt", "README.md"]
        );
        assert_eq!(e.selected, 1, "selection follows its row");
        e.selected = 0;
        e.toggle(0);
        e.toggle(1);
        assert!(e.rows[1].expanded);
        e.selected = 2;
        e.toggle(0);
        assert_eq!(e.selected, 0, "selection inside collapsed dir moves to it");
        e.toggle(99);
        e.expand(2); // file: no-op
        e.collapse(2);
        assert_eq!(e.rows.len(), 5);
    }

    #[test]
    fn refresh_keeps_expansion_and_reveal() {
        let d = fixture("refresh");
        let mut e = Explorer::new(&d);
        e.expand(0);
        fs::write(d.join("src/added.rs"), "").unwrap();
        e.refresh();
        assert!(e.rows.iter().any(|n| n.name == "added.rs"));
        let mut e = Explorer::new(&d);
        e.reveal(&d.join("src/nested/deep.rs"));
        assert_eq!(e.rows[e.selected].name, "deep.rs");
        e.reveal(Path::new("/elsewhere"));
        e.reveal(&d.join("missing/x"));
    }

    #[test]
    fn refresh_keeps_the_place() {
        let d = fixture("place");
        let mut e = Explorer::new(&d);
        e.expand(0);
        e.selected = e.rows.iter().position(|n| n.name == "b.txt").unwrap();
        e.follow(3);
        // Scrolled away from the highlight: it stays so.
        e.scroll = 1;
        e.follow(3);
        let top = e.rows[1].name.clone();
        fs::write(d.join("a.txt"), "").unwrap();
        fs::create_dir(d.join("aaa")).unwrap();
        e.refresh();
        e.follow(3);
        assert_eq!(e.rows[e.selected].name, "b.txt");
        assert_eq!(e.rows[e.scroll].name, top);
        // At the top, a new first row is seen.
        e.scroll = 0;
        fs::create_dir(d.join("aa")).unwrap();
        e.refresh();
        assert_eq!((e.scroll, e.rows[0].name.as_str()), (0, "aa"));
    }

    #[test]
    fn open_folders_are_watched() {
        let d = fixture("watch");
        let mut e = Explorer::new(&d);
        let stale = |f: &Folders| f.iter().filter(|(p, s)| Stamp::of(p) != *s).count();
        let first = e.to_watch().unwrap();
        assert_eq!((first.len(), stale(&first)), (1, 0), "the root");
        assert!(e.to_watch().is_none(), "nothing new");
        e.expand(0);
        let open = e.to_watch().unwrap();
        assert_eq!(open[1].0, d.join("src"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("src/by-command.rs"), "").unwrap();
        assert_eq!(stale(&open), 1);
        fs::write(d.join(".gitignore"), "target/\nsrc/\n").unwrap();
        assert_eq!(stale(&open), 2, "what is dimmed changes too");
        e.refresh();
        assert_eq!(stale(&e.to_watch().unwrap()), 0);
        e.collapse(0);
        assert_eq!(e.to_watch().unwrap().len(), 1);
    }

    #[test]
    fn selection_window() {
        let d = fixture("sel");
        let mut e = Explorer::new(&d);
        e.move_selection(10);
        assert_eq!(e.selected, 4);
        e.ensure_visible(2);
        assert_eq!(e.scroll, 3);
        e.move_selection(-10);
        e.ensure_visible(2);
        assert_eq!((e.selected, e.scroll), (0, 0));
        Explorer::default().move_selection(1);
    }

    #[test]
    fn ignored_entries_show_unless_hidden() {
        let d = fixture("ignored");
        let mut e = Explorer::new(&d);
        assert_eq!(e.rows[1].name, "target");
        assert!(e.rows[1].ignored && !e.rows[0].ignored);
        e.expand(1);
        assert!(e.rows[2].name == "out" && e.rows[2].ignored, "inherited");
        e.expand(0);
        e.set_hide_ignored(true);
        assert!(e.rows[0].expanded, "stays open");
        assert!(e.rows.iter().all(|n| !n.ignored && n.name != "target"));
    }
}
