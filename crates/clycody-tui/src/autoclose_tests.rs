//! Closing brackets, quotes and tags, end to end.

use std::fs;

use clycody_layout::Rect;

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, key, typ};

fn open(tag: &str, name: &str, text: &str) -> App {
    let (mut a, d) = app(tag);
    fs::write(d.join(name), text).unwrap();
    a.open_path(&d.join(name)).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    key(&mut a, "ctrl+end");
    a
}

#[test]
fn a_function_typed_as_usual() {
    let mut a = open("ac-php", "a.php", "<?php\n");
    typ(&mut a, "function f($a) {");
    key(&mut a, "enter");
    typ(&mut a, "return [\"k\" => g(\"it's\")];");
    let want = "<?php\nfunction f($a) {\n    return [\"k\" => g(\"it's\")];\n}";
    assert_eq!(active_text(&a), want, "typing what was added steps over it");
    key(&mut a, "ctrl+z");
    assert_ne!(active_text(&a), want);
}

#[test]
fn strings_and_comments_are_left_alone() {
    let mut a = open("ac-rs", "a.rs", "");
    typ(&mut a, "// don't say \"");
    assert_eq!(active_text(&a), "// don't say \"");
    key(&mut a, "enter");
    typ(&mut a, "fn f<'a>(x: &'a str");
    assert!(active_text(&a).ends_with("fn f<'a>(x: &'a str)"));
}

#[test]
fn tags_close_in_markup_only() {
    let mut a = open("ac-html", "a.html", "");
    typ(&mut a, "<ul class=\"x\">");
    key(&mut a, "enter");
    typ(&mut a, "<li>a");
    let want = "<ul class=\"x\">\n  <li>a</li>\n</ul>";
    assert_eq!(active_text(&a), want);
    let mut a = open("ac-tpl", "a.php", "<p><?= $a ?>");
    typ(&mut a, "<b>");
    assert!(active_text(&a).ends_with("<b></b>"));
    let mut a = open("ac-cmp", "a.php", "<?php\n$x = $a ");
    typ(&mut a, "<b>");
    assert!(active_text(&a).ends_with("$a <b>"));
}

#[test]
fn backspace_and_closing_lines() {
    let mut a = open("ac-back", "a.js", "");
    typ(&mut a, "f([");
    key(&mut a, "backspace");
    assert_eq!(active_text(&a), "f()");
    let mut a = open("ac-dedent", "b.js", "if (a) {\n  b\n  ");
    typ(&mut a, "}");
    assert_eq!(active_text(&a), "if (a) {\n  b\n}");
}

#[test]
fn can_be_turned_off() {
    let mut a = open("ac-off", "a.js", "");
    let src =
        clycody_config::ConfigSources::new(None, &a.root, &["editor.auto_close=false".into()]);
    a.reload_config(src.unwrap().load());
    typ(&mut a, "f(\"");
    assert_eq!(active_text(&a), "f(\"");
}

#[test]
fn closing_lines_are_right_in_long_files_too() {
    let text = format!("{}if (a) {{\n  ", "f();\n".repeat(2_500));
    let mut a = open("ac-long", "a.js", &text);
    typ(&mut a, "if (b) x = ");
    key(&mut a, "delete");
    typ(&mut a, "{");
    key(&mut a, "delete");
    key(&mut a, "enter");
    typ(&mut a, "}");
    assert!(active_text(&a).ends_with("if (a) {\n  if (b) x = {\n  }"));
}
