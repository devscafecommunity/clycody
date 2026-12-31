//! End-to-end tests of find, replace and the workspace search.

use std::fs;
use std::sync::atomic::AtomicU64;

use clycody_layout::Rect;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::app::{App, Focus};
use crate::app_tests::{H, W, active_text, app, click, key, screen, status, typ};
use crate::input::InputEvent;
use crate::{search, theme, view};

fn has(a: &mut App, text: &str) -> bool {
    screen(a).iter().any(|l| l.contains(text))
}

fn selection(a: &App) -> (usize, usize) {
    let (_, tab, _) = a.active_editor().unwrap();
    let r = a.views[&tab].sel.range();
    (r.start, r.end)
}

/// App with `text` open in the editor.
fn editing(tag: &str, text: &str) -> App {
    let (mut a, d) = app(tag);
    fs::write(d.join("t.txt"), text).unwrap();
    a.open_path(&d.join("t.txt")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    a
}

#[test]
fn find_as_you_type_and_step() {
    let mut a = editing("find", "one two\nTwo é two\n");
    let body = a.frame.panes[0].body;
    key(&mut a, "ctrl+f");
    assert_eq!(a.frame.panes[0].body.y, body.y + 1, "the bar hides no text");
    typ(&mut a, "tw");
    assert_eq!(selection(&a), (4, 6));
    typ(&mut a, "o");
    assert_eq!(selection(&a), (4, 7));
    assert!(has(&mut a, "Find    two") && has(&mut a, "1 of 3"));

    // Every other match is highlighted, also after a wide-byte char.
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| view::render(f, &a)).unwrap();
    let buf = t.backend().buffer().clone();
    let gutter = crate::editor::gutter_width(3);
    let bg = |line: u16, col: u16| buf[(body.x + gutter + col, body.y + 1 + line)].bg;
    let found = theme::find_match().bg.unwrap();
    assert_eq!(bg(1, 0), found);
    assert_eq!((bg(1, 6), bg(1, 8)), (found, found));
    assert_ne!(bg(1, 5), found);
    assert_eq!(bg(0, 4), theme::selection().bg.unwrap());

    // Enter and F3 go on and wrap; the arrows and Shift+F3 go back.
    key(&mut a, "enter");
    assert_eq!(selection(&a), (8, 11));
    key(&mut a, "f3");
    key(&mut a, "down");
    assert_eq!(selection(&a), (4, 7));
    key(&mut a, "up");
    assert_eq!(selection(&a), (14, 17));

    // Options.
    key(&mut a, "alt+c");
    assert!(has(&mut a, "of 2"));
    key(&mut a, "alt+c");
    typ(&mut a, "x");
    assert!(has(&mut a, "No matches"));
    key(&mut a, "ctrl+backspace");
    key(&mut a, "alt+r");
    typ(&mut a, "(t");
    assert!(has(&mut a, "unclosed group"));
    key(&mut a, "backspace");
    key(&mut a, "backspace");
    typ(&mut a, "^.");
    assert!(has(&mut a, "of 2"));

    // Other keys do not reach the text; shortcuts still work.
    key(&mut a, "ctrl+a");
    key(&mut a, "pagedown");
    assert!(active_text(&a).starts_with("one two"));
    key(&mut a, "ctrl+p");
    assert!(a.palette.is_some());
    key(&mut a, "esc");

    // Closing keeps the query for F3.
    key(&mut a, "esc");
    assert!(!a.find.open);
    assert_eq!(a.frame.panes[0].body, body);
    key(&mut a, "ctrl+end");
    key(&mut a, "f3");
    assert_eq!(selection(&a), (0, 1));
}

#[test]
fn clicking_moves_between_the_bar_and_the_text() {
    let mut a = editing("find-click", "abc abc\n");
    key(&mut a, "ctrl+h");
    typ(&mut a, "abc");
    let bar = a.find.rect;
    click(&mut a, bar.x + 12, bar.y + 1);
    a.handle(InputEvent::Paste("x\n".into()));
    assert_eq!(a.find.replacement.text(), "x");
    let body = a.frame.panes[0].body;
    click(&mut a, body.x + 5, body.y);
    typ(&mut a, "Z");
    assert_eq!(active_text(&a), "Zabc abc\n");
    assert!(has(&mut a, "2 matches"), "still open and up to date");
    key(&mut a, "esc");
    assert!(!a.find.open);
}

#[test]
fn replace_one_and_all() {
    let mut a = editing("replace", "a1 b22 a3\nc4\n");
    key(&mut a, "ctrl+h");
    key(&mut a, "alt+r");
    typ(&mut a, r"([a-z])(\d+)");
    key(&mut a, "tab");
    typ(&mut a, "$2${1}é");
    key(&mut a, "enter");
    assert_eq!(active_text(&a), "1aé b22 a3\nc4\n");
    assert_eq!(selection(&a), (4, 7), "the next match is ready");
    key(&mut a, "alt+enter");
    assert_eq!(active_text(&a), "1aé 22bé 3aé\n4cé\n");
    assert_eq!(status(&a).0, "Replaced 3 matches (Ctrl+Z undoes all)");
    key(&mut a, "ctrl+z");
    assert_eq!(active_text(&a), "1aé b22 a3\nc4\n");

    // Without regex, `$` and `\n` are just text.
    let mut a = editing("replace-literal", "x.y x.y\n");
    key(&mut a, "ctrl+h");
    typ(&mut a, ".");
    key(&mut a, "tab");
    typ(&mut a, r"$0\n");
    key(&mut a, "alt+enter");
    assert_eq!(active_text(&a), "x$0\\ny x$0\\ny\n");

    // A replacement containing the query is not replaced again.
    let mut a = editing("replace-grow", "aa\n");
    key(&mut a, "ctrl+h");
    typ(&mut a, "a");
    key(&mut a, "tab");
    typ(&mut a, "aa");
    key(&mut a, "enter");
    key(&mut a, "enter");
    assert_eq!(active_text(&a), "aaaa\n");
}

#[test]
fn the_selected_text_is_the_query() {
    let mut a = editing("find-sel", "foo bar foo\n");
    for _ in 0..3 {
        key(&mut a, "shift+right");
    }
    key(&mut a, "ctrl+f");
    assert!(has(&mut a, "1 of 2"));
    // Following edits made elsewhere, and other files.
    key(&mut a, "esc");
    let (mut b, _) = app("find-none");
    key(&mut b, "ctrl+f");
    assert!(!b.find.open && status(&b).0.contains("Open a file"));
}

/// Does what the UI loop does with a queued search.
fn finish_search(a: &mut App) {
    let req = a.search_out.take().expect("a search was queued");
    let mut batches = Vec::new();
    search::run(&req, &AtomicU64::new(req.id), |b| {
        batches.push(b);
        true
    });
    for b in batches {
        a.search_batch(b);
    }
    a.prepare(Rect::new(0, 0, W, H));
}

#[test]
fn search_the_workspace() {
    let mut a = editing("search", "saved\n");
    typ(&mut a, "gamma ray ");
    key(&mut a, "alt+f");
    assert!(has(&mut a, "Search in Workspace") && has(&mut a, "match case: off"));
    key(&mut a, "enter");
    assert!(has(&mut a, "type what to search for"));
    key(&mut a, "alt+c");
    assert!(has(&mut a, "match case: on"));
    key(&mut a, "alt+c");
    typ(&mut a, "GAMMA");
    key(&mut a, "enter");
    assert!(a.prompt.is_none());
    finish_search(&mut a);
    assert_eq!(a.focus, Focus::Panel);
    assert_eq!(status(&a).0, "2 results for \"GAMMA\"");
    assert!(has(&mut a, "SEARCH 2"));
    assert!(has(&mut a, "notes.txt:2:1  gamma"));
    assert!(has(&mut a, "t.txt:1:1  gamma ray"), "unsaved text counts");
    key(&mut a, "enter");
    assert!(active_text(&a).starts_with("alpha"));
    assert_eq!(selection(&a), (11, 16), "the match is selected");

    // Late results of an older search are dropped.
    let late = search::SearchBatch {
        id: 0,
        hits: a.places.rows.clone(),
        done: true,
    };
    key(&mut a, "alt+f");
    for _ in 0..8 {
        key(&mut a, "backspace");
    }
    typ(&mut a, "nothing like this");
    key(&mut a, "enter");
    a.search_batch(late);
    finish_search(&mut a);
    assert!(a.places.rows.is_empty());
    assert!(status(&a).0.starts_with("No results"));
    assert_eq!(a.focus, Focus::Editor);
}
