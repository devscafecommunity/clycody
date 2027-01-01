//! Brackets, guides and indentation, end to end.

use std::fs;

use clycody_layout::Rect;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, key, screen, status};
use crate::theme;

fn open(tag: &str, name: &str, text: &str) -> App {
    let (mut a, d) = app(tag);
    fs::write(d.join(name), text).unwrap();
    a.open_path(&d.join(name)).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    a
}

fn head(a: &App) -> usize {
    let (_, tab, _) = a.active_editor().unwrap();
    a.views[&tab].sel.head
}

/// Foreground of the nth `c` on screen.
fn color(a: &mut App, c: &str, nth: usize) -> Color {
    let area = ratatui::layout::Rect::new(0, 0, W, H);
    let mut buf = Buffer::empty(area);
    a.prepare(Rect::new(0, 0, W, H));
    crate::view::draw(&mut buf, a);
    let body = a.body_of(a.ws.focused());
    let cells = (body.y..body.bottom()).flat_map(|y| (body.x..body.right()).map(move |x| (x, y)));
    let mut found = cells.filter(|p| buf[*p].symbol() == c);
    buf[found.nth(nth).unwrap()].fg
}

#[test]
fn brackets_are_coloured_by_depth_and_unmatched_ones_marked() {
    let mut a = open("br-color", "a.rs", "fn f() { (g(\"{\")); }\nfn h() {\n");
    let level = |d| theme::bracket(d, true).fg.unwrap();
    assert_eq!(color(&mut a, "{", 0), level(0));
    assert_eq!(color(&mut a, "(", 1), level(1));
    assert_eq!(color(&mut a, "(", 2), level(2));
    let wrong = theme::bracket(0, false).fg.unwrap();
    assert_ne!(color(&mut a, "{", 1), wrong, "in a string");
    assert_eq!(color(&mut a, "{", 2), wrong, "never closed");
    // Prose has brackets too, but they mean nothing.
    let mut a = open("br-prose", "a.txt", "so :) fine\n");
    assert_ne!(color(&mut a, ")", 0), wrong);
}

#[test]
fn jumps_between_the_brackets_of_a_pair() {
    let mut a = open(
        "br-jump",
        "a.php",
        "<?php\nreturn [\n    'a' => [1, 2],\n];\n",
    );
    for _ in 0..3 {
        key(&mut a, "down");
    }
    assert_eq!(head(&a), 34);
    for want in [13, 34] {
        key(&mut a, "alt+b");
        assert_eq!(head(&a), want);
    }
    key(&mut a, "up");
    key(&mut a, "alt+b");
    assert_eq!(head(&a), 13, "the pair around the cursor");
    key(&mut a, "ctrl+home");
    key(&mut a, "alt+b");
    assert!(status(&a).0.contains("No brackets"));
    let mut a = open("br-alone", "a.rs", "[\n");
    key(&mut a, "alt+b");
    assert!(status(&a).0.contains("no pair"));
}

#[test]
fn guides_show_the_indentation() {
    let text = "a:\n  b:\n    c: 1\n\n    d: 2\ne: 1\n";
    let mut a = open("guides", "a.yaml", text);
    let shown = screen(&mut a);
    let lines: Vec<&String> = shown.iter().filter(|l| l.contains("│ │ ")).collect();
    assert!(lines.iter().any(|l| l.contains("│ │ c: 1")), "{shown:#?}");
    assert!(lines.len() >= 3, "the blank line too: {shown:#?}");
    // The block with the cursor stands out.
    let on = theme::indent_guide(true).fg.unwrap();
    let off = theme::indent_guide(false).fg.unwrap();
    assert_eq!(color(&mut a, "│", 0), on);
    for _ in 0..2 {
        key(&mut a, "down");
    }
    assert_eq!((color(&mut a, "│", 0), color(&mut a, "│", 2)), (off, on));
    let src =
        clycody_config::ConfigSources::new(None, &a.root, &["editor.indent_guides=false".into()]);
    a.reload_config(src.unwrap().load());
    assert!(!screen(&mut a).iter().any(|l| l.contains("│ c: 1")));
}

#[test]
fn tab_indents_like_the_file() {
    for (name, text, want) in [
        ("two.php", "a\n  b\n", "  "),
        ("tabs.rs", "a\n\tb\n", "\t"),
        ("new.go", "", "\t"),
        ("new.js", "", "  "),
        ("new.php", "", "    "),
    ] {
        let mut a = open(&format!("ind-{name}"), name, text);
        key(&mut a, "tab");
        assert_eq!(active_text(&a), format!("{want}{text}"), "{name}");
    }
}

#[test]
fn long_files_wait_for_a_pause() {
    let text = "fn f() {}\n".repeat(2_500);
    let mut a = open("br-long", "a.rs", &text);
    let level = theme::bracket(0, true).fg.unwrap();
    key(&mut a, "enter");
    key(&mut a, "[");
    let (_, _, doc) = a.active_editor().unwrap();
    let at = |a: &App, pos| a.structure[&doc].brackets.at(pos);
    assert!(at(&a, 1).is_none(), "not looked at yet");
    assert_eq!(at(&a, 6).unwrap().partner, Some(7), "moved along");
    assert_eq!(color(&mut a, "{", 0), level);
    assert!(a.next_deadline().is_some());
    std::thread::sleep(std::time::Duration::from_millis(320));
    assert!(a.tick(std::time::Instant::now()));
    a.prepare(Rect::new(0, 0, W, H));
    assert!(at(&a, 1).is_some());
    assert!(a.structure_deadline().is_none());
}
