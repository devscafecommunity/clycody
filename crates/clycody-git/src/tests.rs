//! Against real repositories.

use super::*;
use std::fs;
use std::process::Command;

struct Repo(PathBuf);

impl Repo {
    fn folder(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("clycody-git-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Self(d.canonicalize().unwrap())
    }

    fn new(tag: &str) -> Self {
        let r = Self::folder(tag);
        r.git(&["init", "-q", "-b", "main"]);
        r.git(&["config", "user.name", "T"]);
        r.git(&["config", "user.email", "t@example.com"]);
        r.git(&["config", "commit.gpgsign", "false"]);
        r
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git").current_dir(&self.0).args(args).output();
        let out = out.unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    fn write(&self, name: &str, text: &str) {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn run(&self, req: Request) -> Vec<Event> {
        let mut out = Vec::new();
        run(&self.0, req, |e| out.push(e));
        out
    }

    fn status(&self) -> Status {
        match self.run(Request::Refresh).pop() {
            Some(Event::Status(Ok(Some(s)))) => s,
            other => panic!("{other:?}"),
        }
    }

    /// `"staged unstaged path"` per file, `.` for no change.
    fn files(&self) -> Vec<String> {
        let mark = |k: Option<Kind>| k.map_or('.', Kind::letter);
        let files = self.status().files;
        let row = |f: &FileChange| format!("{}{} {}", mark(f.staged), mark(f.unstaged), f.path);
        files.iter().map(row).collect()
    }

    fn diff(&self, path: &str, staged: bool, untracked: bool) -> String {
        let of = DiffOf {
            path: path.into(),
            from: None,
            staged,
            untracked,
        };
        match self.run(Request::Diff(of)).pop() {
            Some(Event::Diff(_, text)) => text,
            other => panic!("{other:?}"),
        }
    }
}

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|s| s.to_string()).collect()
}

#[test]
fn stage_commit_and_diff() {
    let r = Repo::new("flow");
    r.write("a b.txt", "one\n");
    r.write("dir/é.txt", "x\n");
    assert_eq!(r.status().branch, "main");
    assert_eq!(r.files(), [".U a b.txt", ".U dir/é.txt"]);
    assert!(r.diff("a b.txt", false, true).ends_with("\n+one\n"));

    // Also before the first commit.
    r.run(Request::Stage(names(&["a b.txt", "dir/é.txt"])));
    assert_eq!(r.files(), ["A. a b.txt", "A. dir/é.txt"]);
    r.run(Request::Unstage(names(&["dir/é.txt"])));
    assert_eq!(r.files(), ["A. a b.txt", ".U dir/é.txt"]);

    let events = r.run(Request::Commit("#1 first\n".into()));
    let Event::Committed(Ok(line)) = &events[0] else {
        panic!("{events:?}")
    };
    assert!(line.ends_with("#1 first"), "{line}");
    assert!(matches!(&events[1], Event::Status(Ok(Some(s))) if s.files.len() == 1));

    // Staged and unstaged parts of one file.
    r.write("a b.txt", "two\n");
    r.run(Request::Stage(names(&["a b.txt"])));
    r.write("a b.txt", "three\n");
    assert_eq!(r.files(), ["MM a b.txt", ".U dir/é.txt"]);
    assert_eq!(r.diff("a b.txt", true, false), "@@ -1 +1 @@\n-one\n+two\n");
    assert_eq!(
        r.diff("a b.txt", false, false),
        "@@ -1 +1 @@\n-two\n+three\n"
    );

    // A deleted file can be staged, and a rename is one change.
    fs::remove_file(r.0.join("a b.txt")).unwrap();
    r.run(Request::Stage(names(&["a b.txt"])));
    assert_eq!(r.files()[0], "D. a b.txt");
    r.write("c.txt", "one\n");
    r.run(Request::Stage(names(&["c.txt"])));
    let s = r.status();
    assert_eq!(s.files[0].staged, Some(Kind::Renamed));
    assert_eq!(s.files[0].path, "c.txt");
    assert_eq!(s.files[0].from.as_deref(), Some("a b.txt"));
}

#[test]
fn errors_are_one_clear_line() {
    let r = Repo::folder("none");
    assert_eq!(r.run(Request::Refresh), [Event::Status(Ok(None))]);

    let r = Repo::new("errors");
    r.write("a", "1\n");
    let events = r.run(Request::Commit("nothing staged".into()));
    assert!(matches!(&events[0], Event::Committed(Err(e)) if e.contains("nothing added")));
    let events = r.run(Request::Stage(names(&["missing"])));
    assert!(matches!(&events[0], Event::Failed(e) if e.contains("missing")));
    assert!(matches!(&events[1], Event::Status(Ok(Some(_)))));
}

#[test]
fn names_are_not_patterns() {
    let r = Repo::new("literal");
    r.write("*.txt", "1\n");
    r.write("b.txt", "1\n");
    r.write("-x", "1\n");
    r.run(Request::Stage(names(&["*.txt", "-x"])));
    assert_eq!(r.files(), ["A. *.txt", "A. -x", ".U b.txt"]);
}

#[test]
fn reading_runs_nothing_from_the_repository() {
    let r = Repo::new("untrusted");
    r.write(".gitattributes", "*.txt diff=evil\n");
    r.write("a.txt", "1\n");
    r.git(&["add", "."]);
    r.git(&["commit", "-qm", "x"]);
    r.write("a.txt", "2\n");
    let hit = r.0.join("hit");
    let evil = format!("touch '{}'; false", hit.display());
    for key in ["core.fsmonitor", "diff.external", "diff.evil.textconv"] {
        r.git(&["config", key, &evil]);
    }
    assert_eq!(r.files(), [".M a.txt"]);
    assert!(r.diff("a.txt", false, false).contains("+2"));
    assert!(!hit.exists());
}

#[test]
fn branches_and_conflicts() {
    let r = Repo::new("merge");
    r.write("a", "1\n");
    r.git(&["add", "."]);
    r.git(&["commit", "-qm", "1"]);
    r.git(&["checkout", "-qb", "side"]);
    r.write("a", "2\n");
    r.git(&["commit", "-qam", "2"]);
    r.git(&["branch", "-q", "--set-upstream-to=main"]);
    let s = r.status();
    assert_eq!((s.branch.as_str(), s.ahead, s.behind), ("side", 1, 0));
    r.git(&["checkout", "-q", "main"]);
    r.write("a", "3\n");
    r.git(&["commit", "-qam", "3"]);
    let merge = Command::new("git")
        .current_dir(&r.0)
        .args(["merge", "side"])
        .output();
    assert!(!merge.unwrap().status.success());
    assert_eq!(r.files(), [".! a"]);
    r.git(&["merge", "--abort"]);
    r.git(&["checkout", "-q", "--detach"]);
    assert_eq!(r.status().branch.len(), 7);
}

#[test]
fn large_diffs_are_cut() {
    let r = Repo::new("large");
    r.write("big", &"line\n".repeat(300_000));
    assert_eq!(r.diff("big", false, true), "File too large to show");
    r.git(&["add", "."]);
    assert!(r.diff("big", true, false).len() <= MAX_DIFF);
}
