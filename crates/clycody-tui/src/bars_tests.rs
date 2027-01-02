//! End-to-end tests of scrollbars and the minimap.

use std::fs;

use clycody_layout::{Mods, Rect};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

use crate::app::{App, Focus};
use crate::app_tests::{H, W, app, key, screen, typ};
use crate::bars::{Bar, Scrolls};
use crate::input::{Button, InputEvent, MouseInput, MouseKind};
use crate::{theme, view};

fn draw(a: &mut App, w: u16) -> Buffer {
    a.prepare(Rect::new(0, 0, w, H));
    let mut t = Terminal::new(TestBackend::new(w, H)).unwrap();
    t.draw(|f| view::render(f, a)).unwrap();
    t.backend().buffer().clone()
}

fn mouse(a: &mut App, kind: MouseKind, col: u16, row: u16, w: u16) {
    a.handle(InputEvent::Mouse(MouseInput {
        kind,
        col,
        row,
        mods: Mods::NONE,
    }));
    a.prepare(Rect::new(0, 0, w, H));
}

const PRESS: MouseKind = MouseKind::Down(Button::Left);
const DRAG: MouseKind = MouseKind::Drag(Button::Left);
const RELEASE: MouseKind = MouseKind::Up(Button::Left);

fn editing(tag: &str, name: &str, text: &str, w: u16) -> App {
    let (mut a, d) = app(tag);
    fs::write(d.join(name), text).unwrap();
    a.open_path(&d.join(name)).unwrap();
    a.prepare(Rect::new(0, 0, w, H));
    a
}

fn bar(a: &App, map: bool, wanted: impl Fn(Scrolls) -> bool) -> Option<Bar> {
    let found = |b: &&Bar| b.map.is_some() == map && wanted(b.scrolls);
    a.bars().iter().find(found).cloned()
}

fn lines(s: Scrolls) -> bool {
    matches!(s, Scrolls::Lines(..))
}

fn columns(s: Scrolls) -> bool {
    matches!(s, Scrolls::Columns(..))
}

fn scroll(a: &App) -> (usize, usize) {
    let (_, tab, _) = a.active_editor().unwrap();
    (a.views[&tab].scroll_line, a.views[&tab].scroll_col)
}

#[test]
fn the_scrollbar_is_dragged_and_clicked() {
    let mut a = editing("bars", "t.txt", &"line\n".repeat(500), W);
    let b = bar(&a, false, lines).unwrap();
    let body = a.frame.panes[0].body;
    assert_eq!((b.rect.x, b.rect.h), (body.right(), body.h));
    let max = 501 - body.h as usize;

    // Grab the thumb and drag to the end, past the edge and sideways.
    mouse(&mut a, PRESS, b.rect.x, b.rect.y, W);
    mouse(&mut a, DRAG, b.rect.x - 9, b.rect.y + 10, W);
    let middle = scroll(&a).0;
    assert!(middle > 100 && middle < max, "{middle}");
    mouse(&mut a, DRAG, b.rect.x, H - 1, W);
    assert_eq!(scroll(&a).0, max);
    mouse(&mut a, DRAG, b.rect.x, 0, W);
    assert_eq!(scroll(&a).0, 0);
    mouse(&mut a, RELEASE, b.rect.x, 0, W);
    let (_, tab, _) = a.active_editor().unwrap();
    assert_eq!(a.views[&tab].sel.head, 0, "the cursor stays");

    // A click on the track jumps there, and the wheel works on top of it.
    mouse(&mut a, PRESS, b.rect.x, b.rect.bottom() - 1, W);
    mouse(&mut a, RELEASE, b.rect.x, b.rect.bottom() - 1, W);
    assert_eq!(scroll(&a).0, max);
    mouse(&mut a, MouseKind::ScrollUp, b.rect.x, b.rect.y + 1, W);
    assert_eq!(scroll(&a).0, max - 3);
    // Typing goes back to the cursor.
    typ(&mut a, "x");
    assert_eq!(scroll(&a).0, 0);

    // Short files have no bar.
    let a = editing("bars-short", "t.txt", "one\ntwo\n", W);
    assert!(a.bars().is_empty(), "{:?}", a.bars());
}

#[test]
fn long_lines_get_a_horizontal_bar() {
    let text = format!("short\n{}END\n", "x".repeat(300));
    let mut a = editing("bars-wide", "t.txt", &text, W);
    let b = bar(&a, false, columns).unwrap();
    let body = a.frame.panes[0].body;
    assert_eq!((b.rect.y, b.rect.w), (body.bottom(), body.w));
    assert!(!screen(&mut a).iter().any(|l| l.contains("END")));
    mouse(&mut a, PRESS, b.rect.x, b.rect.y, W);
    mouse(&mut a, DRAG, W - 1, b.rect.y, W);
    assert!(screen(&mut a).iter().any(|l| l.contains("xEND")));
    mouse(&mut a, DRAG, 0, b.rect.y, W);
    assert_eq!(scroll(&a).1, 0);
}

#[test]
fn the_minimap_shows_and_navigates_the_file() {
    const WIDE: u16 = 160;
    let text = "fn main() {\n    let a = 1;\n}\n\n".repeat(200);
    let mut a = editing("minimap", "m.rs", &text, WIDE);
    let m = bar(&a, true, lines).unwrap();
    assert_eq!((m.rect.w, m.start), (10, 0));
    let buf = draw(&mut a, WIDE);
    // "fn main() {", "    let a = 1;", "}" and "": dots 1 3 4 5, then 1 2 5.
    let row: String = (m.rect.x..m.rect.right())
        .map(|x| buf[(x, m.rect.y)].symbol().to_string())
        .collect();
    assert_eq!(row.trim_end(), "⠝⠓");
    assert_eq!(
        Some(buf[(m.rect.x, m.rect.y)].fg),
        theme::syntax(clycody_syntax::Highlight::Keyword).fg
    );
    let viewport = theme::minimap_viewport().bg.unwrap();
    assert_eq!(buf[(m.rect.x, m.rect.y)].bg, viewport);
    assert_ne!(buf[(m.rect.x, m.rect.bottom() - 1)].bg, viewport);

    // A click centres the line under the pointer; a drag moves the view.
    let y = m.rect.y + 20;
    mouse(&mut a, PRESS, m.rect.x + 2, y, WIDE);
    let page = a.frame.panes[0].body.h as usize;
    assert_eq!(scroll(&a).0, 80 - page / 2);
    mouse(&mut a, DRAG, m.rect.x + 2, H + 5, WIDE);
    assert_eq!(scroll(&a).0, 801 - page);
    mouse(&mut a, DRAG, m.rect.x + 2, 0, WIDE);
    assert_eq!(scroll(&a).0, 0);
    mouse(&mut a, RELEASE, m.rect.x + 2, 0, WIDE);

    // It gives its room back in narrow panes and when turned off.
    let text_w = a.frame.panes[0].body.w;
    key(&mut a, "alt+m");
    a.prepare(Rect::new(0, 0, WIDE, H));
    assert_eq!(a.frame.panes[0].body.w, text_w + 10);
    key(&mut a, "alt+m");
    a.prepare(Rect::new(0, 0, W, H));
    assert!(bar(&a, true, lines).is_none(), "72 columns are too few");
}

#[test]
fn lists_and_previews_have_bars() {
    let text = "# Title\n\npara\n\n".repeat(80);
    let mut a = editing("bars-lists", "t.md", &text, W);
    let dir = a.root.clone();
    for i in 0..60 {
        fs::write(dir.join(format!("f{i:02}.txt")), "").unwrap();
    }
    a.explorer.refresh();
    a.prepare(Rect::new(0, 0, W, H));
    let e = bar(&a, false, |s| s == Scrolls::Explorer).unwrap();
    mouse(&mut a, PRESS, e.rect.x, e.rect.y + e.start, W);
    mouse(&mut a, DRAG, e.rect.x, H - 1, W);
    mouse(&mut a, RELEASE, e.rect.x, H - 1, W);
    assert_eq!(a.explorer.scroll, e.max, "not pulled back to the selection");
    assert!(screen(&mut a).iter().any(|l| l.contains("t.md")));
    a.focus = Focus::Explorer;
    key(&mut a, "home");
    assert_eq!(a.explorer.scroll, 0);

    // The preview beside its editor stays where it is dragged.
    a.focus = Focus::Editor;
    key(&mut a, "alt+v");
    let p = bar(&a, false, |s| matches!(s, Scrolls::Preview(..))).unwrap();
    let Scrolls::Preview(_, tab) = p.scrolls else {
        unreachable!()
    };
    mouse(&mut a, PRESS, p.rect.x, p.rect.y, W);
    mouse(&mut a, DRAG, p.rect.x, p.rect.y + 12, W);
    assert!(a.previews[&tab].scroll > 50);
}

#[test]
fn matches_are_marked_on_the_scrollbar() {
    let text = format!("{}needle\n{}", "a\n".repeat(250), "a\n".repeat(250));
    let mut a = editing("bars-marks", "t.txt", &text, W);
    key(&mut a, "ctrl+f");
    typ(&mut a, "needle");
    let buf = draw(&mut a, W);
    let b = bar(&a, false, lines).unwrap();
    let marked: Vec<u16> = (0..b.rect.h)
        .filter(|i| buf[(b.rect.x, b.rect.y + i)].symbol() == "■")
        .collect();
    assert_eq!(marked, [b.rect.h / 2]);
}

fn wheel(a: &mut App, kind: MouseKind, at: (u16, u16), mods: Mods) {
    a.handle(InputEvent::Mouse(MouseInput {
        kind,
        col: at.0,
        row: at.1,
        mods,
    }));
    a.prepare(Rect::new(0, 0, W, H));
}

#[test]
fn wide_tables_and_code_scroll_sideways_in_previews() {
    let cells = "abcdefghij ".repeat(12);
    let long = format!("{}LAST", "-".repeat(150));
    let text = format!("words\n\n| A | B |\n|---|---|\n| 1 | {cells}END |\n\n```\n{long}\n```\n");
    let mut a = editing("bars-md-wide", "t.md", &text, W);
    a.run(clycody_layout::Action::MarkdownPreview);
    a.prepare(Rect::new(0, 0, W, H));
    let sideways = |s: Scrolls| matches!(s, Scrolls::PreviewColumns(..));
    let b = bar(&a, false, sideways).unwrap();
    let body = a.frame.panes[0].body;
    assert_eq!((b.rect.y, b.rect.w), (body.bottom(), body.w));
    let tab = a.ws.active_tab().unwrap().id;
    assert!(!screen(&mut a).concat().contains("LAST"));

    // Drag to the end, and back with the keys.
    mouse(&mut a, PRESS, b.rect.x, b.rect.y, W);
    mouse(&mut a, DRAG, b.rect.right() + 9, b.rect.y, W);
    mouse(&mut a, RELEASE, b.rect.right() + 9, b.rect.y, W);
    assert_eq!(a.previews[&tab].col, b.max);
    assert!(screen(&mut a).concat().contains("LAST"));
    key(&mut a, "right");
    assert_eq!(a.previews[&tab].col, b.max, "not past the end");
    key(&mut a, "left");
    assert_eq!(a.previews[&tab].col, b.max - 4);

    // What is selected is what is under the pointer.
    key(&mut a, "right");
    let rows = screen(&mut a);
    let row = rows.iter().position(|r| r.contains("LAST")).unwrap();
    let at = rows[row].find("LAST").unwrap();
    let col = rows[row][..at].chars().count() as u16;
    for _ in 0..2 {
        mouse(&mut a, PRESS, col + 1, row as u16, W);
        mouse(&mut a, RELEASE, col + 1, row as u16, W);
    }
    assert_eq!(a.preview_selection(tab).as_deref(), Some("LAST"));

    // The wheel, tilted or with Shift.
    let at = (body.x + 3, body.y + 3);
    let before = a.previews[&tab].col;
    wheel(&mut a, MouseKind::ScrollLeft, at, Mods::NONE);
    let tilted = a.previews[&tab].col;
    assert!(tilted < before);
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    wheel(&mut a, MouseKind::ScrollUp, at, shift);
    assert!(a.previews[&tab].col < tilted);
}

#[test]
fn previews_that_fit_have_no_horizontal_bar() {
    let mut a = editing("bars-md-fit", "t.md", &"many words ".repeat(60), W);
    a.run(clycody_layout::Action::MarkdownPreview);
    a.prepare(Rect::new(0, 0, W, H));
    assert!(bar(&a, false, |s| s.sideways()).is_none());
}

#[test]
fn shift_and_the_wheel_scroll_editors_sideways() {
    let mut a = editing("bars-shift", "t.txt", &"x".repeat(400), W);
    let body = a.frame.panes[0].body;
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    wheel(&mut a, MouseKind::ScrollDown, (body.x + 9, body.y), shift);
    assert!(scroll(&a).1 > 0);
}

#[test]
fn tab_strips_scroll_with_arrows_and_the_wheel() {
    let (mut a, d) = app("bars-tabs");
    for i in 0..12 {
        let path = d.join(format!("long-name-{i:02}.txt"));
        fs::write(&path, "x").unwrap();
        a.open_path(&path).unwrap();
    }
    a.prepare(Rect::new(0, 0, W, H));
    let strip = |a: &mut App| screen(a)[0].clone();
    assert!(strip(&mut a).contains("name-11") && !strip(&mut a).contains("name-00"));
    let arrows = a.frame.panes[0].arrows.clone();
    assert!(arrows[0].more && !arrows[1].more);
    let active = a.ws.active_tab().unwrap().id;
    for _ in 0..20 {
        mouse(&mut a, PRESS, arrows[0].rect.x, 0, W);
        mouse(&mut a, RELEASE, arrows[0].rect.x, 0, W);
    }
    assert!(strip(&mut a).contains("name-00") && !strip(&mut a).contains("name-11"));
    assert_eq!(a.ws.active_tab().unwrap().id, active, "only looked at");

    // One turn of the wheel is one tab, over a tab too.
    let x = a.frame.panes[0].tab_bar.x + 2;
    wheel(&mut a, MouseKind::ScrollDown, (x, 0), Mods::NONE);
    assert!(strip(&mut a).contains("name-01") && !strip(&mut a).contains("name-00"));

    // A click on a tab in view keeps the strip; another way to go to one
    // out of view shows it.
    let before = strip(&mut a);
    mouse(&mut a, PRESS, x, 0, W);
    mouse(&mut a, RELEASE, x, 0, W);
    assert_eq!(strip(&mut a), before);
    a.open_path(&d.join("long-name-09.txt")).unwrap();
    assert!(strip(&mut a).contains("name-09"));
}

#[test]
fn code_in_previews_has_a_copy_button() {
    let long = "y".repeat(150);
    let text = format!("intro\n\n```sh\nmake\n\tmake test\n```\n\n> ```\n> {long}\n> ```\n");
    let mut a = editing("md-copy", "t.md", &text, W);
    a.run(clycody_layout::Action::MarkdownPreview);
    a.prepare(Rect::new(0, 0, W, H));
    let press = |a: &mut App, nth: usize| {
        let rows = screen(a);
        let found = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.contains(" Copy "));
        let (y, row) = found.map(|(y, r)| (y as u16, r.clone())).nth(nth).unwrap();
        let x = row[..row.find("Copy").unwrap()].chars().count() as u16;
        mouse(a, PRESS, x, y, W);
        mouse(a, RELEASE, x, y, W);
        row
    };
    assert!(press(&mut a, 0).contains(" sh "));
    assert_eq!(a.clipboard, "make\n\tmake test");
    assert_eq!(a.status.as_ref().unwrap().text, "Copied 2 lines of code");
    // It stays in place when the code is scrolled sideways.
    for _ in 0..50 {
        key(&mut a, "right");
    }
    press(&mut a, 1);
    assert_eq!(a.clipboard, long);
    // Beside it there is nothing to press.
    a.clipboard.clear();
    let y = screen(&mut a)
        .iter()
        .position(|r| r.contains(" Copy "))
        .unwrap() as u16;
    let x = a.frame.panes[0].body.x + 9;
    mouse(&mut a, PRESS, x, y, W);
    mouse(&mut a, RELEASE, x, y, W);
    assert_eq!(a.clipboard, "");
}

#[test]
fn shell_code_in_previews_has_a_run_button() {
    use crate::sessions::TermRequest;
    use clycody_term::TermEvent;
    let long = "echo ".to_string() + &"z".repeat(150);
    let text = format!("```bash\nmake\n```\n\n```php\nx();\n```\n\n```sh\n{long}\n```\n");
    let mut a = editing("md-run", "t.md", &text, W);
    a.run(clycody_layout::Action::MarkdownPreview);
    a.prepare(Rect::new(0, 0, W, H));
    let preview = a.ws.active_tab().unwrap().id;
    let press = |a: &mut App, nth: usize| {
        let pane = a.ws.tabs().find(|(_, t)| t.id == preview).unwrap().0;
        a.ws.activate(pane, preview);
        let rows = screen(a);
        let found = rows.iter().enumerate().filter(|(_, r)| r.contains(" Run "));
        let (y, row) = found.map(|(y, r)| (y as u16, r)).nth(nth).unwrap();
        let x = row[..row.find(" Run ").unwrap()].chars().count() as u16 + 1;
        mouse(a, PRESS, x, y, W);
        mouse(a, RELEASE, x, y, W);
    };
    let runs = screen(&mut a)
        .iter()
        .filter(|r| r.contains(" Run "))
        .count();
    assert_eq!(runs, 2, "not for PHP");
    a.term_out.clear();
    press(&mut a, 0);
    let Some(TermRequest::Spawn { id, spec }) = a.term_out.first().cloned() else {
        panic!("{:?}", a.term_out);
    };
    assert_eq!(spec.command.as_deref(), Some("bash"));
    assert_eq!(spec.args, ["-e", "-c", "make"]);
    assert_eq!(spec.cwd, a.root);
    assert!(screen(&mut a).concat().contains("▸ make"));

    // While it runs the button only shows it; then it runs again there.
    a.term_out.clear();
    a.last_click_reset();
    press(&mut a, 0);
    let spawns = |a: &App| {
        let spawn = |r: &&TermRequest| matches!(r, TermRequest::Spawn { .. });
        a.term_out.iter().filter(spawn).count()
    };
    assert_eq!((spawns(&a), a.terms.sessions.len()), (0, 1));
    a.term_event(TermEvent::Exited {
        id,
        code: Some(0),
        error: None,
    });
    a.last_click_reset();
    press(&mut a, 0);
    assert_eq!((spawns(&a), a.terms.sessions.len()), (1, 1));

    // Code that goes on out of view is not run by the first press.
    a.term_out.clear();
    a.ws.bottom.open = false;
    a.previews.get_mut(&preview).unwrap().scroll = 99;
    a.last_click_reset();
    a.prepare(Rect::new(0, 0, W, H));
    let pane = a.ws.tabs().find(|(_, t)| t.id == preview).unwrap().0;
    a.ws.activate(pane, preview);
    let last = screen(&mut a)
        .iter()
        .filter(|r| r.contains(" Run "))
        .count()
        - 1;
    press(&mut a, last);
    assert_eq!(spawns(&a), 0);
    assert!(a.status.as_ref().unwrap().text.contains("Run again"));
    press(&mut a, last);
    assert_eq!(spawns(&a), 0, "a double click is no answer");
    a.last_click_reset();
    press(&mut a, last);
    assert_eq!((spawns(&a), a.terms.sessions.len()), (1, 2));
}
