//! Formatting, end to end, with the answers of programs made up.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clycody_layout::Rect;
use clycody_lsp::{LspCommand, LspEvent, Position, PositionEncoding, Range, Reply, RequestKind};

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, key, status, typ};
use crate::format::FormatError;

fn open(tag: &str, name: &str, text: &str, settings: &[&str]) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    let set: Vec<String> = settings.iter().map(ToString::to_string).collect();
    let src = clycody_config::ConfigSources::new(None, &d, &set).unwrap();
    a.configure(src.load());
    fs::write(d.join(name), text).unwrap();
    a.open_path(&d.join(name)).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    a.io_out.clear();
    (a, d.join(name))
}

/// Answers the program asked for.
fn answer(a: &mut App, result: Result<&str, FormatError>) {
    let job = a.format_out.take().expect("a program was asked for");
    a.format_done(&job, result.map(str::to_string));
}

fn server_request(a: &mut App) -> Option<u64> {
    let found = a.io_out.iter().find_map(|r| match &r.cmd {
        LspCommand::Request(r) if matches!(r.kind, RequestKind::Formatting { .. }) => Some(r.id),
        _ => None,
    });
    a.io_out.clear();
    found
}

#[test]
fn a_program_formats_as_one_undo_step() {
    let (mut a, _) = open("fmt-run", "a.ts", "const a={b:1}\nx( )\n", &[]);
    key(&mut a, "ctrl+end");
    key(&mut a, "alt+shift+i");
    answer(&mut a, Ok("const a = { b: 1 };\nx();\n"));
    assert_eq!(active_text(&a), "const a = { b: 1 };\nx();\n");
    assert_eq!(status(&a).0, "Formatted");
    key(&mut a, "ctrl+z");
    assert_eq!(active_text(&a), "const a={b:1}\nx( )\n");
    key(&mut a, "alt+shift+i");
    answer(&mut a, Ok("const a={b:1}\nx( )\n"));
    assert_eq!(status(&a).0, "Already formatted");
}

#[test]
fn the_next_one_is_tried_then_the_server() {
    let (mut a, _) = open("fmt-next", "a.ts", "a  \n", &[]);
    key(&mut a, "alt+shift+i");
    for _ in ["prettier", "biome"] {
        answer(&mut a, Err(FormatError::Missing));
    }
    let id = server_request(&mut a).expect("the server was asked");
    let at = |character| Position { line: 0, character };
    let range = Range {
        start: at(1),
        end: at(3),
    };
    let reply = Reply::Edits {
        edits: vec![(range, ";".into())],
        encoding: PositionEncoding::Utf16,
    };
    a.handle_lsp(LspEvent::Response {
        id,
        result: Ok(reply),
    });
    assert_eq!(active_text(&a), "a;\n");
}

#[test]
fn without_any_it_says_how_to_install_one() {
    let (mut a, _) = open("fmt-none", "a.php", "<?php\n", &[]);
    key(&mut a, "alt+shift+i");
    assert!(a.format_out.is_none());
    let id = server_request(&mut a).unwrap();
    a.handle_lsp(LspEvent::Response {
        id,
        result: Err("no language server is running for this file".into()),
    });
    let (text, _) = status(&a);
    assert!(text.contains("npm install -g intelephense"), "{text}");
    let (mut a, _) = open("fmt-txt", "a.txt", "a\n", &[]);
    key(&mut a, "alt+shift+i");
    assert!(status(&a).0.contains("No formatter"));
}

#[test]
fn errors_and_late_answers_change_nothing() {
    let (mut a, _) = open("fmt-late", "a.ts", "a\n", &[]);
    key(&mut a, "alt+shift+i");
    answer(&mut a, Err(FormatError::Failed("bad syntax".into())));
    assert_eq!(status(&a), ("prettier: bad syntax".into(), true));
    key(&mut a, "alt+shift+i");
    typ(&mut a, "b");
    answer(&mut a, Ok("x\n"));
    assert_eq!(active_text(&a), "ba\n");
    key(&mut a, "alt+shift+i");
    assert!(a.next_deadline().is_some());
    assert!(a.tick(Instant::now() + Duration::from_secs(11)));
    assert!(status(&a).0.contains("too long"));
    answer(&mut a, Ok("x\n"));
    assert_eq!(active_text(&a), "ba\n");
}

#[test]
fn saving_formats_when_asked_to_and_saves_in_any_case() {
    let on = ["format.on_save=true"];
    let (mut a, path) = open("fmt-save", "a.ts", "a\n", &on);
    let disk = || fs::read_to_string(&path).unwrap();
    typ(&mut a, "b");
    key(&mut a, "ctrl+s");
    answer(&mut a, Ok("ba;\n"));
    assert_eq!(disk(), "ba;\n");
    typ(&mut a, "(");
    key(&mut a, "ctrl+s");
    answer(&mut a, Err(FormatError::Failed("bad syntax".into())));
    assert_eq!(disk(), active_text(&a));
    assert!(status(&a).0.starts_with("Saved, not formatted"));
    // Typing meanwhile does not stop it either.
    key(&mut a, "ctrl+s");
    typ(&mut a, "c");
    answer(&mut a, Ok("x\n"));
    assert_eq!(disk(), active_text(&a));

    let (mut a, path) = open("fmt-off", "a.ts", "a\n", &[]);
    typ(&mut a, "b");
    key(&mut a, "ctrl+s");
    assert!(a.format_out.is_none());
    assert_eq!(fs::read_to_string(path).unwrap(), "ba\n");
}
