//! The Search tab, end to end.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use clycody_layout::{Action, Rect, TabContent};

use crate::app::{App, Focus};
use crate::app_tests::{H, W, active_text, app, click, key, screen, typ};
use crate::input::InputEvent;
use crate::search::{self, SearchBatch};
use crate::search_ui::{Area, Row, layout, toggles};

fn has(a: &mut App, text: &str) -> bool {
    screen(a).iter().any(|l| l.contains(text))
}

/// Waits for the pause in typing, then does what the UI loop does.
fn finish(a: &mut App) {
    a.tick(Instant::now() + Duration::from_secs(1));
    let req = a.search_out.take().expect("a search was queued");
    search::run(&req, &AtomicU64::new(req.id), |b| {
        a.search_batch(b);
        true
    });
    a.prepare(Rect::new(0, 0, W, H));
}

/// Three files with "gamma": 1 match, 2 matches and, ignored by Git, 1.
fn project(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    fs::create_dir(d.join("vendor")).unwrap();
    fs::write(d.join(".gitignore"), "vendor\n").unwrap();
    fs::write(d.join("src/b.php"), "<?php\n  $gamma = Gamma();\n").unwrap();
    fs::write(d.join("vendor/c.php"), "gamma\n").unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    key(&mut a, "alt+f");
    assert!(a.search_has_keys());
    (a, d)
}

fn files(a: &App) -> Vec<(String, usize)> {
    let groups = a.search.groups.iter();
    groups
        .map(|g| (a.relative(&g.path), g.hits.len()))
        .collect()
}

#[test]
fn typing_searches_and_enter_opens() {
    let (mut a, _) = project("search-type");
    assert!(a.search.summary().0.is_empty() && !has(&mut a, "No results"));
    typ(&mut a, "gamma");
    assert!(a.search_out.is_none(), "not on every key");
    assert!(a.next_deadline().is_some() && has(&mut a, "Searching…"));
    finish(&mut a);
    let want = [("notes.txt", 1), ("src/b.php", 2), ("vendor/c.php", 1)];
    assert_eq!(files(&a), want.map(|(f, n)| (f.to_string(), n)));
    assert!(has(&mut a, "4 results in 3 files"));
    assert!(has(&mut a, "2  $gamma = Gamma();"), "without indentation");

    key(&mut a, "down");
    assert_eq!(a.search.area, Area::Results);
    for _ in 0..4 {
        key(&mut a, "down");
    }
    assert_eq!(a.search.rows[a.search.selected], Row::Hit(1, 1));
    key(&mut a, "enter");
    assert!(active_text(&a).starts_with("<?php"));
    let (_, tab, _) = a.active_editor().unwrap();
    let sel = a.views[&tab].sel.range();
    assert_eq!((sel.start, sel.end), (17, 22), "the match is selected");

    // Back: everything is as it was, but for the cursor.
    a.run(Action::SearchWorkspace);
    assert_eq!(a.search.selected, 4);
    assert_eq!((a.search.area, a.search.total()), (Area::Query, 4));
    let tabs = a.ws.tabs().filter(|(_, t)| t.content == TabContent::Search);
    assert_eq!(tabs.count(), 1);
}

#[test]
fn files_narrow_the_search() {
    let (mut a, _) = project("search-files");
    typ(&mut a, "gamma");
    key(&mut a, "tab");
    assert_eq!(a.search.area, Area::Files);
    a.handle(InputEvent::Paste("*.php, !vendor".into()));
    finish(&mut a);
    assert_eq!(files(&a), [("src/b.php".to_string(), 2)]);
    typ(&mut a, ", [x");
    a.tick(Instant::now() + Duration::from_secs(1));
    assert!(a.search_out.is_none() && has(&mut a, "not a valid file pattern"));
}

#[test]
fn options_and_bad_patterns() {
    let (mut a, _) = project("search-options");
    typ(&mut a, "Gamma");
    key(&mut a, "alt+c");
    finish(&mut a);
    assert_eq!(files(&a), [("src/b.php".to_string(), 1)]);
    // The buttons do the same.
    let body = a.body_of(a.ws.focused());
    let case = toggles(layout(body), a.find.options)[0];
    assert!(case.2);
    click(&mut a, case.0.x, case.0.y);
    finish(&mut a);
    assert_eq!(a.search.total(), 4);
    key(&mut a, "alt+r");
    typ(&mut a, "(");
    a.tick(Instant::now() + Duration::from_secs(1));
    assert!(has(&mut a, "unclosed group"));
    for _ in 0..6 {
        key(&mut a, "backspace");
    }
    a.tick(Instant::now() + Duration::from_secs(1));
    assert!(a.search.groups.is_empty() && a.search.summary() == (String::new(), false));
}

#[test]
fn files_fold_and_clicks_open() {
    let (mut a, _) = project("search-click");
    typ(&mut a, "gamma");
    finish(&mut a);
    let list = layout(a.body_of(a.ws.focused())).list;
    click(&mut a, list.x + 2, list.y);
    assert_eq!(a.search.rows.len(), 6, "the first file is folded");
    key(&mut a, "right");
    assert_eq!(a.search.rows.len(), 7);
    key(&mut a, "down");
    key(&mut a, "left");
    assert_eq!((a.search.rows.len(), a.search.selected), (6, 0));
    key(&mut a, "enter");
    assert_eq!(a.search.rows.len(), 7);
    // Typing in the list goes on with the text.
    typ(&mut a, "x");
    assert_eq!(a.search.query.text(), "gammax");
    key(&mut a, "backspace");
    finish(&mut a);
    click(&mut a, list.x + 12, list.y + 1);
    assert!(active_text(&a).starts_with("alpha"));
    a.run(Action::SearchWorkspace);
    key(&mut a, "down");
    key(&mut a, "esc");
    assert_eq!(a.search.area, Area::Query);
    key(&mut a, "esc");
    assert!(!a.search_has_keys() && a.focus == Focus::Editor);
}

#[test]
fn unsaved_text_and_the_selection_count() {
    let (mut a, d) = app("search-unsaved");
    a.open_path(&d.join("notes.txt")).unwrap();
    typ(&mut a, "delta ");
    for _ in 0..6 {
        key(&mut a, "shift+left");
    }
    key(&mut a, "alt+f");
    assert_eq!(a.search.query.text(), "delta ");
    finish(&mut a);
    assert_eq!(files(&a), [("notes.txt".to_string(), 1)]);
    // Renames are followed.
    a.search.moved(&d.join("notes.txt"), &d.join("new.txt"));
    assert_eq!(files(&a), [("new.txt".to_string(), 1)]);
}

#[test]
fn late_results_are_dropped() {
    let (mut a, _) = project("search-late");
    typ(&mut a, "gamma");
    finish(&mut a);
    let late = SearchBatch {
        id: 1,
        hits: a.search.groups[0].hits.clone(),
        done: true,
    };
    typ(&mut a, " nothing like this");
    a.search_batch(late.clone());
    finish(&mut a);
    a.search_batch(late);
    assert!(a.search.groups.is_empty());
    assert!(has(&mut a, "No results"));
}
