//! Files of the workspace, for the explorer, the file palette and the search.
//!
//! What Git ignores is listed too (`files.hide_ignored` changes that), marked
//! and after the rest, so build output never crowds out the project's own
//! files. Only `.git` is always left out.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn walker(dir: &Path, skip_ignored: bool) -> ignore::WalkBuilder {
    let mut b = ignore::WalkBuilder::new(dir);
    b.standard_filters(skip_ignored)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .sort_by_file_name(Ord::cmp);
    b
}

/// An entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Absolute path.
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Directory?
    pub is_dir: bool,
    /// Ignored by Git.
    pub ignored: bool,
}

/// Lists a directory: dirs first, then files, case-insensitive.
pub fn list_dir(dir: &Path, hide_ignored: bool) -> Vec<Entry> {
    let entries = |skip| {
        let walk = walker(dir, skip).max_depth(Some(1)).build();
        walk.filter_map(Result::ok).filter(|e| e.depth() == 1)
    };
    let kept: HashSet<PathBuf> = entries(true).map(ignore::DirEntry::into_path).collect();
    let mut out: Vec<Entry> = entries(false)
        .map(|e| Entry {
            ignored: !kept.contains(e.path()),
            is_dir: e.file_type().is_some_and(|t| t.is_dir()),
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.into_path(),
        })
        .filter(|e| !(hide_ignored && e.ignored))
        .collect();
    out.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    out
}

/// How a file relates to Git.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Tracked, or could be.
    Own,
    /// Ignored by itself, beside the project's own (local settings).
    Ignored,
    /// In a folder ignored as a whole (dependencies, build output).
    Bulk,
}

/// Passes every file under `root` to `each`, those Git ignores last and only
/// if they are not hidden, until it returns false.
pub fn walk_files(root: &Path, hide_ignored: bool, mut each: impl FnMut(PathBuf, Kind) -> bool) {
    let entries = |skip| walker(root, skip).build().filter_map(Result::ok);
    let is_file = |e: &ignore::DirEntry| e.file_type().is_some_and(|t| t.is_file());
    // Files and folders Git does not ignore.
    let mut kept = HashSet::new();
    for e in entries(true) {
        let file = is_file(&e);
        if !hide_ignored {
            kept.insert(e.path().to_path_buf());
        }
        if file && !each(e.into_path(), Kind::Own) {
            return;
        }
    }
    if hide_ignored {
        return;
    }
    for e in entries(false).filter(is_file) {
        if kept.contains(e.path()) {
            continue;
        }
        let beside = e.path().parent().is_some_and(|p| kept.contains(p));
        let kind = if beside { Kind::Ignored } else { Kind::Bulk };
        if !each(e.into_path(), kind) {
            return;
        }
    }
}

/// Files for the palette, relative to the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileIndex {
    /// The project's, with files ignored one by one, sorted.
    pub files: Vec<String>,
    /// Those in folders Git ignores, sorted.
    pub bulk: Vec<String>,
}

/// Indexes at most `limit` files under `root`. `partial` gets the project's
/// own as soon as they are known: the ignored ones can be many more.
pub fn index_files(
    root: &Path,
    limit: usize,
    hide_ignored: bool,
    mut partial: impl FnMut(FileIndex),
) -> FileIndex {
    let mut out = FileIndex::default();
    let mut sent = false;
    walk_files(root, hide_ignored, |path, kind| {
        if kind != Kind::Own && !sent {
            sent = true;
            out.files.sort();
            partial(out.clone());
        }
        if let Ok(p) = path.strip_prefix(root) {
            let p = p.to_string_lossy().replace('\\', "/");
            let list = match kind {
                Kind::Bulk => &mut out.bulk,
                Kind::Own | Kind::Ignored => &mut out.files,
            };
            list.push(p);
        }
        out.files.len() + out.bulk.len() < limit
    });
    out.files.sort();
    out.bulk.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A project with local settings kept out of Git, like Yii's.
    fn fixture(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("clycody-walk-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for dir in ["config", "vendor/lib", ".git"] {
            fs::create_dir_all(d.join(dir)).unwrap();
        }
        for (name, text) in [
            (".gitignore", "vendor/\n"),
            (".git/HEAD", ""),
            ("a.php", ""),
            ("config/.gitignore", "main-local.php\n"),
            ("config/main-local.php", ""),
            ("config/main.php", ""),
            ("vendor/lib/x.php", ""),
        ] {
            fs::write(d.join(name), text).unwrap();
        }
        d
    }

    #[test]
    fn folders_list_ignored_files_marked() {
        let d = fixture("list");
        let list = |dir: &Path, hide| -> Vec<(String, bool)> {
            let entries = list_dir(dir, hide).into_iter();
            entries.map(|e| (e.name, e.ignored)).collect()
        };
        let want = |names: &[(&str, bool)]| -> Vec<(String, bool)> {
            names.iter().map(|(n, i)| (n.to_string(), *i)).collect()
        };
        let root = [
            ("config", false),
            ("vendor", true),
            (".gitignore", false),
            ("a.php", false),
        ];
        assert_eq!(list(&d, false), want(&root), "never .git");
        let config = [
            (".gitignore", false),
            ("main-local.php", true),
            ("main.php", false),
        ];
        assert_eq!(list(&d.join("config"), false), want(&config));
        assert_eq!(list(&d.join("config"), true), want(&[config[0], config[2]]));
    }

    #[test]
    fn index_has_the_project_first() {
        let d = fixture("index");
        let mut partial = Vec::new();
        let all = index_files(&d, 100, false, |i| partial.push(i));
        let own = [
            ".gitignore",
            "a.php",
            "config/.gitignore",
            "config/main.php",
        ];
        let mut local = own.to_vec();
        local.insert(3, "config/main-local.php");
        assert_eq!(all.files, local);
        assert_eq!(all.bulk, ["vendor/lib/x.php"]);
        assert_eq!(partial.len(), 1);
        assert!(partial[0].files == own && partial[0].bulk.is_empty());

        let hidden = index_files(&d, 100, true, |_| panic!("nothing more to come"));
        assert!(hidden.files == own && hidden.bulk.is_empty());
        let few = index_files(&d, 5, false, |_| {});
        assert_eq!((few.files.len(), few.bulk.len()), (5, 0));
    }
}
