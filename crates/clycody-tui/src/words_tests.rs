//! Suggestions without a language server, end to end.

use std::fs;

use clycody_layout::Rect;

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, key, status, typ};

fn open(tag: &str, name: &str, text: &str) -> App {
    let (mut a, d) = app(tag);
    fs::write(d.join(name), text).unwrap();
    a.open_path(&d.join(name)).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    key(&mut a, "ctrl+end");
    a
}

fn shown(a: &App) -> Vec<String> {
    let Some(c) = &a.completion else {
        return Vec::new();
    };
    let rows = (0..c.shown.len()).filter_map(|i| c.item(i));
    rows.map(|i| i.label.clone()).collect()
}

const PHP: &str = "<?php\n$customer = 1;\nfunction customerName() {}\n\n";

#[test]
fn words_and_keywords_while_typing() {
    let mut a = open("words-php", "a.php", PHP);
    typ(&mut a, "c");
    assert!(a.completion.is_none(), "not from the first letter");
    typ(&mut a, "us");
    assert_eq!(shown(&a), ["customer", "customerName"]);
    key(&mut a, "down");
    key(&mut a, "up");
    key(&mut a, "enter");
    assert!(active_text(&a).ends_with("\ncustomer"));
    typ(&mut a, " fore");
    assert!(shown(&a).contains(&"foreach".into()), "{:?}", shown(&a));
    key(&mut a, "tab");
    assert!(active_text(&a).ends_with("customer foreach"));
}

#[test]
fn enter_ends_the_line_unless_a_row_was_chosen() {
    let mut a = open("words-enter", "a.php", PHP);
    typ(&mut a, "custom");
    assert!(a.completion.is_some());
    key(&mut a, "enter");
    assert!(active_text(&a).ends_with("custom\n"));
}

#[test]
fn quiet_in_prose_and_comments_but_there_on_request() {
    let mut a = open("words-prose", "a.txt", "suggestion\n");
    typ(&mut a, "sugg");
    assert!(a.completion.is_none());
    key(&mut a, "ctrl+space");
    assert_eq!(shown(&a), ["suggestion"]);
    key(&mut a, "enter");
    assert!(active_text(&a).ends_with("\nsuggestion"));
    typ(&mut a, " zzz");
    key(&mut a, "ctrl+space");
    assert!(status(&a).0.contains("No suggestions"));
    let mut a = open("words-comment", "a.php", PHP);
    typ(&mut a, "// cust");
    assert!(a.completion.is_none());
}
