//! Git through the `git` program the user has: status, diffs, staging and
//! commits. Every call blocks, so it belongs on a worker thread.
//!
//! Status and diffs run by themselves while a folder is open, and the folder
//! may come from anyone: they are run so that the repository's own settings
//! cannot start programs (no fsmonitor, external diff or textconv).

mod run;
mod status;

use std::path::{Path, PathBuf};

pub use status::{FileChange, Kind, Status};

use run::{Git, error_line};

/// Bytes of a diff that are read; the rest is not shown.
pub const MAX_DIFF: usize = 512 << 10;

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Read the status.
    Refresh,
    /// Add these files to the next commit.
    Stage(Vec<String>),
    /// Take these files out of the next commit.
    Unstage(Vec<String>),
    /// Commit what is staged.
    Commit(String),
    /// Read the diff of one file.
    Diff(DiffOf),
}

/// Which diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOf {
    /// Path from the repository's root.
    pub path: String,
    /// Name before a rename.
    pub from: Option<String>,
    /// What is staged, instead of what is not.
    pub staged: bool,
    /// Git does not know the file yet.
    pub untracked: bool,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The status; `None` outside a repository.
    Status(Result<Option<Status>, String>),
    /// A commit was made (its summary line), or why not.
    Committed(Result<String, String>),
    /// Staging failed.
    Failed(String),
    /// Diff text, from its first hunk.
    Diff(DiffOf, String),
}

/// Runs `req` for the folder `dir`. Changes are followed by the new status.
pub fn run(dir: &Path, req: Request, mut emit: impl FnMut(Event)) {
    let root = match root(dir) {
        Ok(Some(root)) => root,
        Ok(None) => return emit(Event::Status(Ok(None))),
        Err(e) => return emit(Event::Status(Err(e))),
    };
    let git = Git::new(&root);
    match req {
        Request::Refresh => {}
        Request::Diff(of) => {
            let text = diff(&git, &root, &of);
            return emit(Event::Diff(of, text));
        }
        Request::Stage(paths) => {
            if let Err(e) = git.paths(&["add", "-A"], &paths) {
                emit(Event::Failed(e));
            }
        }
        Request::Unstage(paths) => {
            if let Err(e) = git.paths(&["reset", "-q"], &paths) {
                emit(Event::Failed(e));
            }
        }
        Request::Commit(message) => {
            let out = git.output(&["commit", "-F", "-"], Some(&message));
            emit(Event::Committed(out.map(|text| {
                text.lines().next().unwrap_or_default().to_string()
            })));
        }
    }
    let status = git.output(
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ],
        None,
    );
    emit(Event::Status(
        status.map(|text| Some(Status::parse(&root, &text))),
    ));
}

/// Root of the repository `dir` is in.
fn root(dir: &Path) -> Result<Option<PathBuf>, String> {
    let out = Git::new(dir).run(&["rev-parse", "--show-toplevel"], None)?;
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        return Ok(Some(PathBuf::from(text.trim_end_matches(['\n', '\r']))));
    }
    // Anything else (a folder owned by someone else, say) is worth reading.
    let text = String::from_utf8_lossy(&out.stderr);
    if text.contains("not a git repository") {
        Ok(None)
    } else {
        Err(error_line(&text))
    }
}

fn diff(git: &Git, root: &Path, of: &DiffOf) -> String {
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
    if of.untracked {
        let size = std::fs::symlink_metadata(root.join(&of.path)).map_or(0, |m| m.len());
        if size > MAX_DIFF as u64 {
            return "File too large to show".into();
        }
        args.extend(["--no-index", "--", "/dev/null", &of.path]);
    } else {
        if of.staged {
            args.push("--cached");
        }
        args.push("--");
        args.extend(of.from.as_deref());
        args.push(&of.path);
    }
    let text = git.capped(&args, MAX_DIFF);
    // The file is named elsewhere; start at the first change.
    let start = ["\n@@", "\nBinary files"]
        .iter()
        .filter_map(|m| text.find(m))
        .min();
    match start {
        Some(i) => text[i + 1..].to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests;
