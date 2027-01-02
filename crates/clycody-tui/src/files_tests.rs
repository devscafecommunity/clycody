//! End-to-end tests of file operations.

use std::fs;
use std::path::Path;

use clycody_lsp::LspCommand;

use crate::app::{App, Focus};
use crate::app_tests::{H, active_text, app, click, key, screen, status, typ};
use crate::input::InputEvent;

fn has(a: &mut App, text: &str) -> bool {
    screen(a).iter().any(|l| l.contains(text))
}

fn select(a: &mut App, name: &str) {
    a.focus = Focus::Explorer;
    let row = a.explorer.rows.iter().position(|n| n.name == name);
    a.explorer.selected = row.unwrap_or_else(|| panic!("{name} not in the explorer"));
}

fn clear_input(a: &mut App) {
    key(a, "end");
    for _ in 0..12 {
        key(a, "ctrl+backspace");
    }
}

/// Stands in for the trash, so tests leave the real one alone.
fn remove(path: &Path) -> Result<(), String> {
    let gone = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    gone.map_err(|e| e.to_string())
}

#[test]
fn create_files_and_folders() {
    let (mut a, d) = app("fops-create");
    a.set_files(vec!["notes.txt".into()]);
    select(&mut a, "src");
    key(&mut a, "n");
    assert!(has(&mut a, "New File") && has(&mut a, "│ src/"));
    typ(&mut a, "deep/mod.rs");
    key(&mut a, "enter");
    assert!(a.prompt.is_none());
    assert!(d.join("src/deep/mod.rs").is_file());
    assert_eq!(a.focus, Focus::Editor, "the new file is open");
    assert!(has(&mut a, "◆ mod.rs"), "and shown in the explorer");
    assert_eq!(a.files, ["notes.txt", "src/deep/mod.rs"]);

    // Ctrl+N starts in the active file's folder; errors keep the text.
    key(&mut a, "ctrl+n");
    typ(&mut a, "mod.rs");
    key(&mut a, "enter");
    assert!(has(&mut a, "already exists") && has(&mut a, "src/deep/mod.rs"));
    clear_input(&mut a);
    typ(&mut a, "../evil");
    key(&mut a, "enter");
    assert!(has(&mut a, "must be inside the workspace"));
    assert!(!d.parent().unwrap().join("evil").exists());
    key(&mut a, "esc");
    assert!(a.prompt.is_none());

    // Folders: their own command, or a trailing slash.
    select(&mut a, "notes.txt");
    key(&mut a, "shift+n");
    typ(&mut a, "one");
    key(&mut a, "enter");
    key(&mut a, "n");
    clear_input(&mut a);
    a.handle(InputEvent::Paste("two/\n".into()));
    key(&mut a, "enter");
    assert!(d.join("one").is_dir() && d.join("two").is_dir());
    assert!(has(&mut a, "▸ two"));

    // A click outside cancels.
    key(&mut a, "ctrl+n");
    click(&mut a, 2, H - 3);
    assert!(a.prompt.is_none());
}

#[test]
fn rename_keeps_open_documents_working() {
    let (mut a, d) = app("fops-rename");
    a.set_files(vec!["notes.txt".into(), "src/main.rs".into()]);
    a.open_path(&d.join("src/main.rs")).unwrap();
    typ(&mut a, "// ");
    a.io_out.clear();

    // F2 in the editor renames the active file; typing goes before ".rs".
    key(&mut a, "f2");
    typ(&mut a, "2");
    key(&mut a, "enter");
    assert!(d.join("src/main2.rs").is_file() && !d.join("src/main.rs").exists());
    assert!(screen(&mut a)[0].contains("main2.rs ●"), "still unsaved");
    let cmds: Vec<_> = a.io_out.drain(..).map(|r| r.cmd).collect();
    assert!(
        matches!(&cmds[..], [LspCommand::DidClose { path }, LspCommand::DidOpen { path: new, text, .. }]
            if path.ends_with("main.rs") && new.ends_with("main2.rs") && text.starts_with("// ")),
        "{cmds:?}"
    );
    key(&mut a, "ctrl+s");
    let saved = fs::read_to_string(d.join("src/main2.rs")).unwrap();
    assert!(saved.starts_with("// fn main"));
    key(&mut a, "ctrl+z");
    assert!(active_text(&a).starts_with("fn main"), "undo survives");

    // Renaming a folder moves the files open inside it and stays expanded.
    select(&mut a, "src");
    key(&mut a, "f2");
    clear_input(&mut a);
    typ(&mut a, "lib/core");
    key(&mut a, "enter");
    assert!(d.join("lib/core/main2.rs").is_file());
    assert_eq!(a.files, ["lib/core/main2.rs", "notes.txt"]);
    assert!(has(&mut a, "core"));
    a.focus = Focus::Editor;
    key(&mut a, "ctrl+s");
    assert!(!d.join("src").exists(), "saving does not bring it back");

    // Never over another file; the same name is not an error.
    select(&mut a, "notes.txt");
    key(&mut a, "f2");
    key(&mut a, "enter");
    assert!(a.prompt.is_none());
    key(&mut a, "f2");
    clear_input(&mut a);
    typ(&mut a, "lib/core/main2.rs");
    key(&mut a, "enter");
    assert!(has(&mut a, "already exists") && d.join("notes.txt").is_file());
}

#[test]
fn a_new_extension_changes_the_language() {
    let (mut a, d) = app("fops-lang");
    a.open_path(&d.join("notes.txt")).unwrap();
    let doc = a.active_editor().unwrap().2;
    assert!(!a.syntax.contains_key(&doc));
    key(&mut a, "f2");
    clear_input(&mut a);
    typ(&mut a, "notes.py");
    key(&mut a, "enter");
    assert!(a.syntax.contains_key(&doc));
    assert_eq!(a.language_id(doc), Some("python"));
}

#[test]
fn delete_asks_and_closes_tabs() {
    let (mut a, d) = app("fops-delete");
    a.trash = remove;
    a.set_files(vec!["notes.txt".into(), "src/main.rs".into()]);
    a.open_path(&d.join("notes.txt")).unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    key(&mut a, "alt+shift+d");
    typ(&mut a, "x");

    select(&mut a, "src");
    key(&mut a, "delete");
    assert!(has(
        &mut a,
        "folder src to the trash and discard its unsaved"
    ));
    key(&mut a, "esc");
    assert!(d.join("src").exists());
    key(&mut a, "delete");
    key(&mut a, "enter");
    assert!(!d.join("src").exists());
    assert_eq!(a.docs.len(), 1);
    assert!(
        a.ws.tabs()
            .all(|(_, t)| a.title(t.content.doc().unwrap()) == "notes.txt")
    );
    assert_eq!(a.files, ["notes.txt"]);
    assert!(!has(&mut a, "▾ src"));

    // Without a trash nothing is lost.
    a.trash = |_| Err("no trash here".into());
    select(&mut a, "notes.txt");
    key(&mut a, "delete");
    key(&mut a, "enter");
    assert!(has(&mut a, "no trash here") && d.join("notes.txt").exists());
    key(&mut a, "esc");

    // Files outside the workspace are left alone.
    let other = d.with_extension("outside.txt");
    fs::write(&other, "").unwrap();
    a.open_path(&other).unwrap();
    a.run(clycody_layout::Action::FileDelete);
    assert!(a.prompt.is_none() && status(&a).1);
    let _ = fs::remove_file(other);
}

#[test]
fn files_ignored_by_git_are_shown_unless_hidden() {
    use crate::app::IndexRequest;
    use crate::walk::index_files;
    let (mut a, d) = app("ignored");
    fs::write(d.join(".gitignore"), "main-local.php\nvendor/\n").unwrap();
    fs::create_dir(d.join("vendor")).unwrap();
    for name in ["main-local.php", "main.php", "vendor/main.php"] {
        fs::write(d.join(name), "<?php\n").unwrap();
    }
    a.explorer.refresh();
    let index = |a: &mut App| {
        let req = a.index_out.take().unwrap();
        let found = index_files(&d, 100, req.hide_ignored, |_| {});
        a.index_done(req.id, found);
        req
    };
    assert_eq!(index(&mut a), IndexRequest::default());
    assert!(screen(&mut a).concat().contains("main-local.php"));
    let labels = |a: &App| -> Vec<String> {
        let p = a.palette.as_ref().unwrap();
        p.items.iter().map(|i| i.label.clone()).collect()
    };
    key(&mut a, "ctrl+p");
    typ(&mut a, "main");
    assert_eq!(
        labels(&a),
        [
            "main.php",
            "src/main.rs",
            "main-local.php",
            "vendor/main.php"
        ]
    );
    typ(&mut a, "-local");
    assert_eq!(labels(&a), ["main-local.php"]);
    key(&mut a, "esc");

    let src = clycody_config::ConfigSources::new(None, &d, &["files.hide_ignored=true".into()]);
    a.reload_config(src.unwrap().load());
    assert!(!screen(&mut a).concat().contains("main-local.php"));
    let old = crate::walk::FileIndex::default();
    a.index_done(0, old);
    assert!(!a.files.is_empty(), "an old answer is dropped");
    assert!(index(&mut a).hide_ignored);
    assert!(a.bulk_files.is_empty() && a.files.contains(&"main.php".into()));
}

#[test]
fn the_palette_looks_for_new_files() {
    let (mut a, d) = app("palette-again");
    a.index_out = None;
    a.set_files(vec!["old.txt".into()]);
    fs::write(d.join("by-command.txt"), "").unwrap();
    key(&mut a, "ctrl+p");
    let req = a.index_out.take().expect("looks again");
    assert!(req.again);
    assert!(a.files.contains(&"old.txt".to_string()), "until it is done");
    let index = crate::walk::index_files(&d, 99, req.hide_ignored, |_| {});
    a.index_done(req.id, index);
    let items = &a.palette.as_ref().unwrap().items;
    assert!(items.iter().any(|i| i.label == "by-command.txt"));
    key(&mut a, "esc");
    key(&mut a, "ctrl+p");
    assert!(a.index_out.is_none(), "not every time");
}
