//! `git status --porcelain=v2 --branch -z`.

use std::path::{Path, PathBuf};

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// New.
    Added,
    /// Changed.
    Modified,
    /// Removed.
    Deleted,
    /// Moved.
    Renamed,
    /// Not known to git yet.
    Untracked,
    /// Changed on both sides of a merge.
    Conflict,
}

impl Kind {
    /// One-letter mark.
    pub fn letter(self) -> char {
        match self {
            Kind::Added => 'A',
            Kind::Modified => 'M',
            Kind::Deleted => 'D',
            Kind::Renamed => 'R',
            Kind::Untracked => 'U',
            Kind::Conflict => '!',
        }
    }

    fn from_code(c: char) -> Option<Self> {
        match c {
            '.' => None,
            'A' => Some(Kind::Added),
            'D' => Some(Kind::Deleted),
            'R' | 'C' => Some(Kind::Renamed),
            _ => Some(Kind::Modified),
        }
    }
}

/// A file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Path from the repository's root.
    pub path: String,
    /// Name before a rename.
    pub from: Option<String>,
    /// Change in the next commit.
    pub staged: Option<Kind>,
    /// Change not staged.
    pub unstaged: Option<Kind>,
}

/// State of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// Root folder.
    pub root: PathBuf,
    /// Branch, or the commit when none is checked out.
    pub branch: String,
    /// Commits the remote does not have.
    pub ahead: usize,
    /// Commits only the remote has.
    pub behind: usize,
    /// Changed files, in git's order.
    pub files: Vec<FileChange>,
}

impl Status {
    /// Reads git's output.
    pub(crate) fn parse(root: &Path, text: &str) -> Self {
        let mut out = Status {
            root: root.into(),
            ..Default::default()
        };
        let mut commit = "";
        let mut records = text.split('\0');
        while let Some(record) = records.next() {
            let (tag, rest) = record.split_once(' ').unwrap_or((record, ""));
            match tag {
                "#" => match rest.split_once(' ') {
                    Some(("branch.oid", oid)) => commit = oid,
                    Some(("branch.head", name)) => out.branch = name.into(),
                    Some(("branch.ab", ab)) => {
                        let mut n = ab.split(' ').map(|n| n[1..].parse().unwrap_or(0));
                        out.ahead = n.next().unwrap_or(0);
                        out.behind = n.next().unwrap_or(0);
                    }
                    _ => {}
                },
                "1" => out.files.extend(change(rest, 8, None)),
                "2" => {
                    let from = records.next().map(str::to_string);
                    out.files.extend(change(rest, 9, from));
                }
                "u" => out.files.extend(change(rest, 10, None).map(|f| FileChange {
                    staged: None,
                    unstaged: Some(Kind::Conflict),
                    ..f
                })),
                "?" => out.files.push(FileChange {
                    path: rest.into(),
                    from: None,
                    staged: None,
                    unstaged: Some(Kind::Untracked),
                }),
                _ => {}
            }
        }
        if out.branch == "(detached)" {
            out.branch = commit.chars().take(7).collect();
        }
        out
    }
}

/// A changed file: `XY` first, its path in field `fields` (the last one, as
/// it may contain spaces).
fn change(rest: &str, fields: usize, from: Option<String>) -> Option<FileChange> {
    let path = rest.splitn(fields, ' ').nth(fields - 1)?;
    let mut codes = rest.chars();
    Some(FileChange {
        path: path.into(),
        from,
        staged: codes.next().and_then(Kind::from_code),
        unstaged: codes.next().and_then(Kind::from_code),
    })
}
