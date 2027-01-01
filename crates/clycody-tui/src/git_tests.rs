//! End-to-end tests of the Git tab, with a real repository.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use clycody_git::Request;
use clycody_layout::{Mods, Rect, TabContent};

use crate::app::{App, Focus};
use crate::app_tests::{H, W, active_text, app, click, key, mouse, screen, status, typ};
use crate::git_ui::{GitButton, Row, buttons, layout};
use crate::input::MouseKind;
use crate::sessions::StatusItem;

fn git(d: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(d).args(args).output();
    let out = out.unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Does what the UI loop does with the queued requests.
fn answer(a: &mut App) {
    for _ in 0..4 {
        for req in std::mem::take(&mut a.git_out) {
            let root = a.root.clone();
            let mut events = Vec::new();
            clycody_git::run(&root, req, |e| events.push(e));
            events.into_iter().for_each(|e| a.git_event(e));
        }
        a.prepare(Rect::new(0, 0, W, H));
    }
}

/// A repository with notes.txt and src/main.rs committed, then notes.txt
/// changed and two files added; the Git tab open.
fn repo(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    git(&d, &["init", "-q", "-b", "main"]);
    for (k, v) in [
        ("user.name", "T"),
        ("user.email", "t@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        git(&d, &["config", k, v]);
    }
    git(&d, &["add", "."]);
    git(&d, &["commit", "-qm", "first"]);
    fs::write(d.join("notes.txt"), "alpha beta\ndelta\n").unwrap();
    fs::write(d.join("new.txt"), "new\n").unwrap();
    fs::write(d.join("src/lib.rs"), "\tlib\n").unwrap();
    key(&mut a, "alt+g");
    answer(&mut a);
    (a, d)
}

fn has(a: &mut App, text: &str) -> bool {
    screen(a).iter().any(|l| l.contains(text))
}

fn selected(a: &App) -> String {
    match a.git.rows[a.git.selected] {
        Row::Group(staged, n) => format!("group {staged} {n}"),
        Row::File(i, staged) => {
            format!("{} {staged}", a.git.status.as_ref().unwrap().files[i].path)
        }
    }
}

fn body(a: &App) -> Rect {
    a.frame.pane(a.ws.focused()).unwrap().body
}

#[test]
fn stage_and_commit_from_the_keyboard() {
    let (mut a, d) = repo("git");
    let s = screen(&mut a);
    for text in [
        "± Git ×",
        "± main",
        "CHANGES 3",
        "M notes.txt",
        "U lib.rs src",
        "± main 3",
    ] {
        assert!(s.iter().any(|l| l.contains(text)), "{text}: {s:#?}");
    }
    assert_eq!(selected(&a), "notes.txt false");
    assert!(has(&mut a, "-gamma") && has(&mut a, "+delta"));

    // Nothing to commit yet.
    key(&mut a, "c");
    assert!(a.prompt.is_none() && status(&a).0.contains("Nothing staged"));
    // Space stages the file and the selection follows it.
    key(&mut a, "space");
    answer(&mut a);
    assert_eq!(selected(&a), "new.txt false");
    assert!(has(&mut a, "STAGED 1") && has(&mut a, "CHANGES 2"));
    assert!(has(&mut a, "+new"), "the diff follows the selection");
    key(&mut a, "home");
    key(&mut a, "down");
    answer(&mut a);
    assert_eq!(selected(&a), "notes.txt true");
    assert!(has(&mut a, "+delta"));

    // A failing commit keeps the message.
    let hook = d.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho 'error: no way' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        key(&mut a, "c");
        assert!(has(&mut a, "Commit 1 file to main"));
        key(&mut a, "enter");
        assert!(a.prompt.as_ref().unwrap().failed, "needs a message");
        typ(&mut a, "second: é");
        key(&mut a, "enter");
        answer(&mut a);
        assert_eq!(status(&a).0, "Commit failed: no way");
    }
    fs::remove_file(&hook).unwrap();
    key(&mut a, "c");
    if a.prompt
        .as_ref()
        .unwrap()
        .input
        .as_ref()
        .unwrap()
        .text()
        .is_empty()
    {
        typ(&mut a, "second: é");
    }
    key(&mut a, "enter");
    answer(&mut a);
    assert!(status(&a).0 == "Committed: second: é", "{:?}", a.status);
    assert_eq!(git(&d, &["log", "-1", "--format=%s"]), "second: é\n");

    // All at once, and back.
    key(&mut a, "a");
    answer(&mut a);
    assert!(has(&mut a, "STAGED 2") && !has(&mut a, "CHANGES"));
    key(&mut a, "u");
    answer(&mut a);
    assert!(has(&mut a, "CHANGES 2") && !has(&mut a, "STAGED"));

    // Enter opens the file; Alt+G goes back to Git, and again to the file.
    key(&mut a, "end");
    key(&mut a, "enter");
    assert_eq!(active_text(&a), "\tlib\n");
    key(&mut a, "alt+g");
    assert!(a.git_has_keys());
    key(&mut a, "alt+g");
    assert_eq!(active_text(&a), "\tlib\n");
}

#[test]
fn the_mouse_does_it_too() {
    let (mut a, d) = repo("git-mouse");
    let l = layout(body(&a));
    // A click selects, one on the checkbox stages, a double click opens.
    click(&mut a, l.list.x + 10, l.list.y + 2);
    answer(&mut a);
    assert_eq!(selected(&a), "new.txt false");
    click(&mut a, l.list.x + 2, l.list.y + 1);
    answer(&mut a);
    assert_eq!(git(&d, &["diff", "--cached", "--name-only"]), "notes.txt\n");
    let press = |a: &mut App, wanted: GitButton| {
        let found = buttons(layout(body(a)).top);
        let rect = found.into_iter().find(|b| b.0 == wanted).unwrap().1;
        click(a, rect.x + 1, rect.y);
        answer(a);
    };
    press(&mut a, GitButton::StageAll);
    assert!(has(&mut a, "STAGED 3"));
    press(&mut a, GitButton::Commit);
    assert!(a.prompt.is_some());
    key(&mut a, "esc");
    a.last_click_reset();
    for _ in 0..2 {
        click(&mut a, l.list.x + 10, l.list.y + 2);
    }
    assert!(a.active_editor().is_some());

    // The tab moves like any other and the status button finds it.
    let rects = a.status_item_rects();
    let button = rects.iter().find(|r| r.0 == StatusItem::Git).unwrap().1;
    click(&mut a, button.x + 1, button.y);
    key(&mut a, "ctrl+alt+right");
    assert_eq!(a.ws.panes().count(), 2);
    assert!(a.git_has_keys());
    answer(&mut a);
    // Narrow: the diff goes below the list.
    let l = layout(body(&a));
    assert_eq!(l.diff.x, l.list.x);
    assert!(l.diff.y > l.list.y);
    key(&mut a, "ctrl+w");
    assert!(a.ws.tabs().all(|(_, t)| t.content != TabContent::Git));
}

#[test]
fn long_lists_and_diffs_scroll() {
    let (mut a, d) = repo("git-scroll");
    for i in 0..60 {
        fs::write(d.join(format!("f{i:02}.txt")), "line\n".repeat(200)).unwrap();
    }
    key(&mut a, "r");
    answer(&mut a);
    key(&mut a, "end");
    answer(&mut a);
    let l = layout(body(&a));
    assert_eq!(a.git.scroll, a.git.rows.len() - l.list.h as usize);
    assert!(has(&mut a, "lib.rs"));
    mouse(
        &mut a,
        MouseKind::ScrollUp,
        l.list.x + 9,
        l.list.y,
        Mods::NONE,
    );
    let scrolled = a.git.scroll;
    assert_eq!(scrolled, a.git.rows.len() - l.list.h as usize - 3);
    // A refresh moves neither the list nor the selection.
    a.git_refresh();
    answer(&mut a);
    assert_eq!(a.git.scroll, scrolled);

    key(&mut a, "up");
    key(&mut a, "up");
    answer(&mut a);
    key(&mut a, "pagedown");
    assert_eq!(a.git.diff_scroll, l.diff.h as usize);
    a.git_refresh();
    answer(&mut a);
    assert_eq!(a.git.diff_scroll, l.diff.h as usize);
    key(&mut a, "up");
    answer(&mut a);
    assert_eq!(a.git.diff_scroll, 0, "another file starts at its top");
}

#[test]
fn refreshes_by_itself_and_after_saving() {
    let (mut a, d) = repo("git-poll");
    let now = Instant::now();
    a.git_tick(now);
    assert!(a.git_out.is_empty(), "just read");
    a.git_tick(now + Duration::from_secs(3));
    assert_eq!(a.git_out, [Request::Refresh]);
    a.git_tick(now + Duration::from_secs(9));
    assert_eq!(a.git_out.len(), 1, "one at a time");
    answer(&mut a);

    // Hidden: less often.
    a.open_path(&d.join("notes.txt")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    let now = Instant::now();
    a.git_tick(now + Duration::from_secs(3));
    assert!(a.git_out.is_empty());
    a.git_tick(now + Duration::from_secs(11));
    assert_eq!(a.git_out.len(), 1);
    answer(&mut a);

    // Staging uses the file on disk, so unsaved text is pointed out.
    typ(&mut a, "x");
    key(&mut a, "alt+g");
    answer(&mut a);
    key(&mut a, "a");
    assert!(status(&a).0.contains("notes.txt has unsaved changes"));
    key(&mut a, "esc");
    a.git_out.clear();
    key(&mut a, "ctrl+s");
    assert_eq!(a.git_out, [Request::Refresh]);
}

#[test]
fn outside_a_repository_it_says_so() {
    let (mut a, _) = app("git-none");
    a.focus = Focus::Editor;
    key(&mut a, "alt+g");
    assert!(has(&mut a, "Reading the repository"));
    a.git_event(clycody_git::Event::Status(Ok(None)));
    assert!(has(&mut a, "not in a Git repository"));
    for k in ["space", "a", "u", "c", "enter", "down", "pagedown"] {
        key(&mut a, k);
    }
    assert!(a.prompt.is_none() && a.git_has_keys());
    a.git_event(clycody_git::Event::Status(Err(
        "git is not installed".into()
    )));
    assert!(has(&mut a, "git is not installed"));
}
