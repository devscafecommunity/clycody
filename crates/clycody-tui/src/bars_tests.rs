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
