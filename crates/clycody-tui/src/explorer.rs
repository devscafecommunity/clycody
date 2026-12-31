//! File explorer: a lazily-expanded tree flattened into visible rows.

use std::path::{Path, PathBuf};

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
    /// Selection and height last brought into view.
    followed: Option<(usize, usize)>,
}

/// Lists a directory: dirs first, then files, case-insensitive; respects
/// `.gitignore` and skips `.git`.
pub fn list_dir(dir: &Path) -> Vec<(PathBuf, String, bool)> {
    let mut out: Vec<(PathBuf, String, bool)> = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.depth() == 1)
        .map(|e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            (
                e.path().to_path_buf(),
                e.file_name().to_string_lossy().into_owned(),
                is_dir,
            )
        })
        .collect();
    out.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    out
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

    /// Re-reads the tree, keeping expanded directories expanded.
    pub fn refresh(&mut self) {
        let expanded: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|n| n.expanded)
            .map(|n| n.path.clone())
            .collect();
        self.rows = children(&self.root, 0);
        let mut i = 0;
        while i < self.rows.len() {
            if self.rows[i].is_dir && expanded.contains(&self.rows[i].path) {
                self.expand(i);
            }
            i += 1;
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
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
        let kids = children(&n.path, n.depth + 1);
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

fn children(dir: &Path, depth: usize) -> Vec<Node> {
    list_dir(dir)
        .into_iter()
        .map(|(path, name, is_dir)| Node {
            path,
            name,
            depth,
            is_dir,
            expanded: false,
        })
        .collect()
}

/// Every non-ignored file under `root`, relative, sorted (at most `limit`).
pub fn index_files(root: &Path, limit: usize) -> Vec<String> {
    let mut out: Vec<String> = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| {
            e.path()
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .take(limit)
        .collect();
    out.sort();
    out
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
        assert_eq!(names(&e), vec!["src", ".gitignore", "b.txt", "README.md"]);
        e.expand(0);
        assert_eq!(
            names(&e),
            vec![
                "src",
                "  nested",
                "  main.rs",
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
        e.collapse(0);
        assert_eq!(names(&e), vec!["src", ".gitignore", "b.txt", "README.md"]);
        assert_eq!(e.selected, 1, "selection follows its row");
        e.selected = 0;
        e.toggle(0);
        e.toggle(1);
        assert!(e.rows[1].expanded);
        e.selected = 2;
        e.toggle(0);
        assert_eq!(e.selected, 0, "selection inside collapsed dir moves to it");
        e.toggle(99);
        e.expand(1); // file: no-op
        e.collapse(1);
        assert_eq!(e.rows.len(), 4);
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
    fn selection_window() {
        let d = fixture("sel");
        let mut e = Explorer::new(&d);
        e.move_selection(10);
        assert_eq!(e.selected, 3);
        e.ensure_visible(2);
        assert_eq!(e.scroll, 2);
        e.move_selection(-10);
        e.ensure_visible(2);
        assert_eq!((e.selected, e.scroll), (0, 0));
        Explorer::default().move_selection(1);
    }

    #[test]
    fn file_index_respects_gitignore() {
        let d = fixture("index");
        let files = index_files(&d, 100);
        assert_eq!(
            files,
            vec![
                ".gitignore",
                "README.md",
                "b.txt",
                "src/main.rs",
                "src/nested/deep.rs"
            ]
        );
        assert_eq!(index_files(&d, 2).len(), 2);
    }
}
