//! The Databases tab, end to end, with a real SQLite file.

use std::path::PathBuf;

use clycody_db::{Catalog, Cell, Db, Error, Table, Target};
use clycody_layout::{Action, Rect, TabContent};
use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::app::App;
use crate::app_tests::{H, W, app, click, key, screen, status, typ};
use crate::db_ui::{Answer, Area, BUTTONS, DbEvent, DbRequest, Job, Link, Pool};

/// The connections, and where their answers arrive.
struct Threads {
    pool: Pool,
    tx: Sender<DbEvent>,
    rx: Receiver<DbEvent>,
}

/// Runs what the app asked for until there is nothing left.
fn work(a: &mut App, threads: &mut Threads) {
    let Threads { pool, tx, rx } = threads;
    while !a.db_out.is_empty() {
        for req in std::mem::take(&mut a.db_out) {
            let (tx, closes) = (tx.clone(), req.job == Job::Close);
            pool.send(req, move |ev| drop(tx.send(ev)));
            if !closes {
                let wait = std::time::Duration::from_secs(5);
                a.db_event(rx.recv_timeout(wait).expect("an answer"));
            }
        }
        let wait = std::time::Duration::from_millis(50);
        while let Ok(ev) = rx.recv_timeout(wait) {
            a.db_event(ev);
        }
    }
    a.prepare(Rect::new(0, 0, W, H));
}

fn open(tag: &str) -> (App, Threads, PathBuf) {
    let (mut a, d) = app(tag);
    std::fs::write(d.join("shop.db"), "").unwrap();
    let (target, _) = Target::parse("shop.db", &d).unwrap();
    let mut db = Db::connect(&target, None).unwrap();
    db.query(
        "",
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, age INT);
         INSERT INTO users VALUES (1, 'Ana', 30), (2, 'Rui', NULL);
         CREATE TABLE loose (x); INSERT INTO loose VALUES ('only');
         CREATE TABLE many (id INTEGER PRIMARY KEY);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 450)
         INSERT INTO many SELECT i FROM n",
    )
    .unwrap();
    a.set_databases_file(Some(d.join("conf/databases")));
    a.run(Action::DatabasesToggle);
    key(&mut a, "a");
    typ(&mut a, "shop.db");
    key(&mut a, "enter");
    let (tx, rx) = unbounded();
    let pool = Pool::default();
    let mut pool = Threads { pool, tx, rx };
    work(&mut a, &mut pool);
    (a, pool, d)
}

fn open_table(a: &mut App, pool: &mut Threads, n: usize) {
    key(a, "home");
    for _ in 0..n {
        key(a, "down");
    }
    key(a, "enter");
    work(a, pool);
}

fn cell(a: &App, row: usize, column: usize) -> Cell {
    a.db.sheet.as_ref().unwrap().rows().unwrap().rows[row][column].clone()
}

fn text(s: &str) -> Cell {
    Cell::Text(s.into())
}

#[test]
fn browse_and_change_a_table() {
    let (mut a, mut pool, d) = open("db-edit");
    let saved = std::fs::read_to_string(d.join("conf/databases")).unwrap();
    assert!(saved.starts_with("sqlite://") && saved.contains("shop.db"));
    // loose, many, users
    open_table(&mut a, &mut pool, 3);
    let shown = screen(&mut a).concat();
    for text in ["users", "name", "Ana", "NULL", "rows 1-2"] {
        assert!(shown.contains(text), "{text}");
    }
    key(&mut a, "right");
    key(&mut a, "enter");
    typ(&mut a, " O'Neil");
    key(&mut a, "enter");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 1), text("Ana O'Neil"));
    key(&mut a, "n");
    key(&mut a, "enter");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 1), Cell::Null);
    key(&mut a, "x");
    assert!(a.prompt.as_ref().unwrap().title.contains("id = 1"));
    key(&mut a, "esc");
    assert!(a.db_out.is_empty());
    key(&mut a, "x");
    key(&mut a, "enter");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 1), text("Rui"));
}

#[test]
fn tables_without_a_key_are_read_only() {
    let (mut a, mut pool, _) = open("db-nokey");
    open_table(&mut a, &mut pool, 1);
    for k in ["enter", "n", "x"] {
        key(&mut a, k);
        assert!(
            a.prompt.is_none() && status(&a).0.contains("primary key"),
            "{k}"
        );
    }
}

#[test]
fn long_tables_come_in_pages() {
    let (mut a, mut pool, _) = open("db-pages");
    open_table(&mut a, &mut pool, 2);
    for (k, first) in [
        ("end", "1"),
        ("down", "201"),
        ("end", "201"),
        ("down", "401"),
    ] {
        key(&mut a, k);
        work(&mut a, &mut pool);
        assert_eq!(cell(&a, 0, 0), text(first), "{k}");
    }
    key(&mut a, "end");
    key(&mut a, "down");
    assert!(a.db_out.is_empty(), "that was the last one");
    key(&mut a, "home");
    key(&mut a, "up");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 0), text("201"));
    assert_eq!(a.db.sheet.as_ref().unwrap().pos.selected, 199);
}

#[test]
fn queries_and_the_question_before_harm() {
    let (mut a, mut pool, _) = open("db-query");
    let run = |a: &mut App, sql: &str| {
        key(a, "q");
        key(a, "ctrl+a");
        typ(a, sql);
        key(a, "f5");
    };
    run(&mut a, "select name from users where age > 1");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 0), text("Ana"));
    run(&mut a, "select nope");
    work(&mut a, &mut pool);
    assert!(screen(&mut a).concat().contains("no such column"));
    run(&mut a, "delete from users");
    assert!(a.db_out.is_empty());
    assert!(a.prompt.as_ref().unwrap().title.contains("every row"));
    key(&mut a, "enter");
    work(&mut a, &mut pool);
    assert!(status(&a).0.contains("2 rows changed"));
    run(&mut a, "create table fresh (a int)");
    work(&mut a, &mut pool);
    let Link::Up(all) = &a.db.all[0].link else {
        panic!("connected");
    };
    assert!(
        all.tables.iter().any(|t| t.name == "fresh"),
        "the list follows"
    );
}

#[test]
fn passwords_are_asked_for_and_never_shown_or_saved() {
    let (mut a, d) = app("db-pass");
    a.set_databases_file(Some(d.join("databases")));
    a.run(Action::DatabasesToggle);
    key(&mut a, "a");
    typ(&mut a, "mysql://me@127.0.0.1/shop");
    key(&mut a, "enter");
    let DbRequest { target, job } = a.db_out.pop().unwrap();
    assert_eq!(job, Job::Connect(None));
    a.db_event(DbEvent {
        target,
        answer: Answer::Tables(Err(Error::Password("Access denied".into()))),
    });
    typ(&mut a, "hunter2");
    let shown = screen(&mut a).concat();
    assert!(!shown.contains("hunter2") && shown.contains("•••••••"));
    key(&mut a, "enter");
    let debug = format!("{:?}", a.db_out);
    assert!(debug.contains("Secret") && !debug.contains("hunter2"));
    key(&mut a, "a");
    typ(&mut a, "mysql://you:hunter2@127.0.0.1/shop");
    key(&mut a, "enter");
    let saved = std::fs::read_to_string(d.join("databases")).unwrap();
    assert!(saved.contains("you@") && !saved.contains("hunter2"));
}

#[test]
fn removing_from_the_list_disconnects() {
    let (mut a, mut pool, d) = open("db-forget");
    key(&mut a, "home");
    key(&mut a, "x");
    assert!(matches!(
        a.db_out[..],
        [DbRequest {
            job: Job::Close,
            ..
        }]
    ));
    work(&mut a, &mut pool);
    assert!(a.db.all.is_empty() && d.join("shop.db").exists());
}

#[test]
fn splitting_does_not_make_a_second_one() {
    let (mut a, _) = app("db-split");
    a.run(Action::DatabasesToggle);
    a.run(Action::SplitVertical);
    let all =
        a.ws.tabs()
            .filter(|(_, t)| t.content == TabContent::Databases);
    assert_eq!(all.count(), 1);
}

#[test]
fn databases_without_tables_are_listed_and_queries_run_in_them() {
    let (mut a, _) = app("db-empty");
    a.run(Action::DatabasesToggle);
    key(&mut a, "a");
    typ(&mut a, "mysql://root:x@127.0.0.1");
    key(&mut a, "enter");
    let target = a.db_out.pop().unwrap().target;
    let answer = |schemas: &[&str]| DbEvent {
        target: target.clone(),
        answer: Answer::Tables(Ok(Catalog {
            schemas: schemas.iter().map(ToString::to_string).collect(),
            tables: vec![Table {
                schema: "shop".into(),
                name: "users".into(),
                view: false,
            }],
        })),
    };
    a.db_event(answer(&["shop", "vollink"]));
    let shown = screen(&mut a).concat();
    assert!(shown.contains("vollink (no tables)") && !shown.contains("shop (no tables)"));
    key(&mut a, "end");
    // One more above it: the same one stays selected.
    a.db_event(answer(&["another", "shop", "vollink"]));
    key(&mut a, "enter");
    assert!(screen(&mut a).concat().contains("SQL on vollink"));
    typ(&mut a, "drop table a");
    key(&mut a, "ctrl+enter");
    assert!(a.prompt.as_ref().unwrap().title.contains("on vollink?"));
    key(&mut a, "enter");
    let job = Job::Query("vollink".into(), "drop table a".into());
    assert_eq!(a.db_out.pop().unwrap().job, job);
}

#[test]
fn tables_made_elsewhere_appear() {
    let (mut a, mut pool, d) = open("db-outside");
    let (target, _) = Target::parse("shop.db", &d).unwrap();
    let mut other = Db::connect(&target, None).unwrap();
    other.query("", "CREATE TABLE migrated (a)").unwrap();
    key(&mut a, "r");
    work(&mut a, &mut pool);
    assert!(screen(&mut a).concat().contains("migrated"));
    other.query("", "CREATE TABLE later (a)").unwrap();
    std::fs::write(d.join("a.txt"), "").unwrap();
    a.open_path(&d.join("a.txt")).unwrap();
    a.run(Action::DatabasesToggle);
    work(&mut a, &mut pool);
    assert!(screen(&mut a).concat().contains("later"));
}

#[test]
fn the_sql_editor_opens_with_the_button_only() {
    let (mut a, mut pool, _) = open("db-sql");
    open_table(&mut a, &mut pool, 3);
    assert!(a.active_editor().is_none());
    assert!(!screen(&mut a).concat().contains("SQL on"));
    let body = a.body_of(a.ws.focused());
    let query = crate::list::buttons(crate::list::layout(body).top, &BUTTONS)[0].1;
    click(&mut a, query.x + 1, query.y);
    assert!(screen(&mut a).concat().contains("SQL on shop.db"));
    // Lines, suggestions with the names of the database, and undo.
    typ(&mut a, "select name");
    key(&mut a, "enter");
    typ(&mut a, "from us");
    let c = a.completion.as_ref().expect("suggestions");
    assert!((0..c.shown.len()).any(|i| c.item(i).unwrap().label == "users"));
    key(&mut a, "tab");
    typ(&mut a, ";");
    key(&mut a, "enter");
    key(&mut a, "enter");
    typ(&mut a, "select 7 as seven;");
    let (_, _, doc) = a.active_editor().unwrap();
    let typed = "select name\nfrom users;\n\nselect 7 as seven;";
    assert_eq!(a.docs[&doc].text(), typed);
    // The statement at the cursor only; the keyboard stays.
    key(&mut a, "f5");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 0), text("7"));
    key(&mut a, "ctrl+home");
    key(&mut a, "ctrl+enter");
    work(&mut a, &mut pool);
    assert_eq!(cell(&a, 0, 0), text("Ana"));
    assert!(a.active_editor().is_some());
    // Out of the editor, closed, and back with the same text.
    key(&mut a, "esc");
    assert_eq!(a.db.area, Area::Rows);
    key(&mut a, "esc");
    key(&mut a, "esc");
    assert!(!screen(&mut a).concat().contains("SQL on"));
    key(&mut a, "q");
    assert_eq!(a.docs[&doc].text(), typed);
    assert!(a.active_editor().is_some());
    // It is no file: nothing to save, and no reason not to quit.
    key(&mut a, "ctrl+s");
    assert!(!status(&a).1);
    a.run(Action::AppQuit);
    assert!(a.should_quit);
}

#[test]
fn the_mouse_works_in_the_sql_editor() {
    let (mut a, _, _) = open("db-sql-mouse");
    key(&mut a, "q");
    typ(&mut a, "select 1");
    key(&mut a, "esc");
    assert!(a.active_editor().is_none());
    let rect = a.text_rect(a.ws.focused());
    let gutter = crate::editor::gutter_width(1);
    click(&mut a, rect.x + gutter + 6, rect.y);
    let (_, tab, _) = a.active_editor().unwrap();
    assert_eq!(a.views[&tab].sel.head, 6);
    assert_eq!(
        crate::view::cursor_position(&a),
        Some((rect.x + gutter + 6, rect.y))
    );
    a.run(Action::TabClose);
    assert!(!a.ws.tabs().any(|(_, t)| t.content == TabContent::Databases));
}
