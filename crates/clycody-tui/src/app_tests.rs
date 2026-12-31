//! End-to-end tests: drive `App` with input events and render into a
//! `TestBackend`, asserting on files, state and screen contents.

use std::fs;
use std::path::PathBuf;

use clycody_layout::{Action, Chord, Key, Mods, Rect, TabContent};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::app::{App, Focus};
use crate::input::{Button, InputEvent, KeyInput, MouseInput, MouseKind};
use crate::view;

pub(crate) const W: u16 = 100;
pub(crate) const H: u16 = 30;

fn fixture(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("clycody-app-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(
        d.join("src/main.rs"),
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
    .unwrap();
    fs::write(d.join("notes.txt"), "alpha beta\ngamma\n").unwrap();
    d
}

pub(crate) fn app(tag: &str) -> (App, PathBuf) {
    let d = fixture(tag);
    let mut a = App::new(&d);
    a.env_nerd_font = false;
    a.prepare(Rect::new(0, 0, W, H));
    (a, d)
}

pub(crate) fn key(a: &mut App, s: &str) {
    let c = Chord::parse(s).unwrap();
    a.handle(InputEvent::Key(KeyInput::with(c.mods, c.key)));
    a.prepare(Rect::new(0, 0, W, H));
}

pub(crate) fn typ(a: &mut App, text: &str) {
    for c in text.chars() {
        a.handle(InputEvent::Key(KeyInput::with(Mods::NONE, Key::Char(c))));
    }
    a.prepare(Rect::new(0, 0, W, H));
}

fn mouse(a: &mut App, kind: MouseKind, col: u16, row: u16, mods: Mods) {
    a.handle(InputEvent::Mouse(MouseInput {
        kind,
        col,
        row,
        mods,
    }));
    a.prepare(Rect::new(0, 0, W, H));
}

pub(crate) fn click(a: &mut App, col: u16, row: u16) {
    mouse(a, MouseKind::Down(Button::Left), col, row, Mods::NONE);
    mouse(a, MouseKind::Up(Button::Left), col, row, Mods::NONE);
}

pub(crate) fn screen(a: &mut App) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| {
        a.prepare(Rect::new(0, 0, W, H));
        view::render(f, a);
    })
    .unwrap();
    let buf = t.backend().buffer().clone();
    (0..H)
        .map(|y| {
            (0..W)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect()
}

pub(crate) fn active_text(a: &App) -> String {
    let (_, _, doc) = a.active_editor().unwrap();
    a.docs[&doc].text()
}

fn cursor(a: &App) -> usize {
    let (_, tab, _) = a.active_editor().unwrap();
    a.views[&tab].sel.head
}

#[test]
fn open_type_undo_save() {
    let (mut a, d) = app("edit");
    a.open_path(&d.join("notes.txt")).unwrap();
    assert_eq!(a.focus, Focus::Editor);
    key(&mut a, "end");
    typ(&mut a, " delta");
    assert_eq!(active_text(&a), "alpha beta delta\ngamma\n");
    let s = screen(&mut a);
    assert!(
        s[0].contains("notes.txt ●"),
        "dirty marker in tab: {}",
        s[0]
    );
    assert!(s[H as usize - 1].contains("Ln 1, Col 17"));
    key(&mut a, "ctrl+z");
    assert_eq!(
        active_text(&a),
        "alpha beta \ngamma\n",
        "undo removes the last word"
    );
    key(&mut a, "ctrl+y");
    key(&mut a, "ctrl+s");
    assert_eq!(
        fs::read_to_string(d.join("notes.txt")).unwrap(),
        "alpha beta delta\ngamma\n"
    );
    assert!(screen(&mut a)[0].contains("notes.txt ×"));
    key(&mut a, "enter");
    typ(&mut a, "x");
    key(&mut a, "backspace");
    key(&mut a, "backspace");
    assert_eq!(active_text(&a), "alpha beta delta\ngamma\n");
}

#[test]
fn long_status_messages_cover_the_rest_of_the_bar() {
    let (mut a, d) = app("status-long");
    a.open_path(&d.join("notes.txt")).unwrap();
    let bar = |a: &mut App, len: usize| {
        a.warn(format!("{}END", "x".repeat(len - 3)));
        screen(a)[H as usize - 1].clone()
    };
    let short = bar(&mut a, 10);
    assert!(short.contains("END") && short.contains("Ln 1") && short.contains("Terminal"));
    let long = bar(&mut a, 55);
    assert!(long.contains("END") && long.contains("Terminal"), "{long}");
    assert!(long.trim_end().ends_with("END"), "no leftovers: {long}");
    let longest = bar(&mut a, W as usize - 2);
    assert!(longest.contains("END"), "{longest}");
}

#[test]
fn render_shows_chrome() {
    let (mut a, d) = app("render");
    let s = screen(&mut a);
    assert!(s[0].contains("EXPLORER"));
    assert!(s.iter().any(|l| l.contains("▸ src")));
    assert!(s.iter().any(|l| l.contains("Go to file")), "welcome screen");
    a.open_path(&d.join("src/main.rs")).unwrap();
    let s = screen(&mut a);
    assert!(
        s.iter().any(|l| l.contains("▾ src")),
        "explorer reveals the open file"
    );
    assert!(s[1].contains("1 ▾ fn main() {"), "{}", s[1]);
    assert!(s[2].contains("println!"));
    assert!(s[H as usize - 1].contains("src/main.rs"));
}

#[test]
fn palette_files_commands_and_goto() {
    let (mut a, _d) = app("palette");
    key(&mut a, "ctrl+p");
    assert!(screen(&mut a).iter().any(|l| l.contains("Indexing")));
    a.set_files(vec!["notes.txt".into(), "src/main.rs".into()]);
    typ(&mut a, "mai");
    let s = screen(&mut a);
    assert!(s.iter().any(|l| l.contains("Go to File")));
    assert!(s.iter().any(|l| l.contains("src/main.rs")));
    key(&mut a, "enter");
    assert!(a.palette.is_none());
    assert!(active_text(&a).starts_with("fn main"));

    key(&mut a, "f1");
    typ(&mut a, "split right");
    assert!(
        screen(&mut a).iter().any(|l| l.contains("Ctrl+\\")),
        "keybinding hint shown"
    );
    key(&mut a, "enter");
    assert_eq!(a.ws.panes().count(), 2);

    key(&mut a, "ctrl+g");
    typ(&mut a, "2:5");
    key(&mut a, "enter");
    assert_eq!(cursor(&a), 12 + 4);

    key(&mut a, "ctrl+p");
    key(&mut a, "esc");
    assert!(a.palette.is_none());
    key(&mut a, "ctrl+shift+p");
    key(&mut a, "backspace");
    key(&mut a, "backspace");
    assert!(a.palette.is_none(), "backspace on empty query closes");
}

#[test]
fn split_focus_and_shared_document() {
    let (mut a, d) = app("split");
    a.open_path(&d.join("notes.txt")).unwrap();
    key(&mut a, "ctrl+\\");
    assert_eq!(a.ws.panes().count(), 2);
    key(&mut a, "alt+left");
    let left = a.ws.focused();
    key(&mut a, "ctrl+home");
    typ(&mut a, ">");
    key(&mut a, "alt+right");
    assert_ne!(a.ws.focused(), left);
    assert_eq!(
        active_text(&a),
        ">alpha beta\ngamma\n",
        "both panes show one buffer"
    );
    assert_eq!(cursor(&a), 0, "a cursor at the insertion point stays put");
    key(&mut a, "end");
    assert_eq!(cursor(&a), 11);
    key(&mut a, "alt+left");
    key(&mut a, "alt+left");
    assert_eq!(
        a.focus,
        Focus::Explorer,
        "left of the leftmost pane is the explorer"
    );
    key(&mut a, "ctrl+e");
    assert_eq!(a.focus, Focus::Editor);
    key(&mut a, "alt+shift+h");
    assert_eq!(a.ws.panes().count(), 3);
    key(&mut a, "alt+up");
    key(&mut a, "alt+down");
    key(&mut a, "ctrl+pagedown");
    key(&mut a, "ctrl+pageup");
}

#[test]
fn close_and_quit_guards() {
    let (mut a, d) = app("guards");
    a.open_path(&d.join("notes.txt")).unwrap();
    typ(&mut a, "x");
    key(&mut a, "ctrl+w");
    assert!(a.active_editor().is_some(), "first close is refused");
    assert!(a.status.as_ref().unwrap().warn);
    key(&mut a, "ctrl+w");
    assert!(a.active_editor().is_none());
    assert!(a.docs.is_empty());

    a.open_path(&d.join("notes.txt")).unwrap();
    typ(&mut a, "y");
    key(&mut a, "ctrl+q");
    assert!(!a.should_quit);
    key(&mut a, "ctrl+q");
    assert!(a.should_quit);
}

#[test]
fn clipboard_copy_cut_paste() {
    let (mut a, d) = app("clip");
    a.open_path(&d.join("notes.txt")).unwrap();
    key(&mut a, "ctrl+c");
    assert_eq!(a.clipboard, "alpha beta\n", "no selection copies the line");
    assert!(a.outbox[0].starts_with("\x1b]52;c;"));
    key(&mut a, "ctrl+x");
    assert_eq!(active_text(&a), "gamma\n");
    key(&mut a, "ctrl+end");
    key(&mut a, "ctrl+v");
    assert_eq!(active_text(&a), "gamma\nalpha beta\n");
    key(&mut a, "ctrl+a");
    key(&mut a, "ctrl+c");
    assert_eq!(a.clipboard, "gamma\nalpha beta\n");
    a.handle(InputEvent::Paste("Z".into()));
    assert_eq!(active_text(&a), "Z");
    key(&mut a, "ctrl+shift+k");
    assert_eq!(active_text(&a), "");
    key(&mut a, "shift+left");
    key(&mut a, "esc");
}

#[test]
fn explorer_keyboard() {
    let (mut a, d) = app("explorer");
    assert_eq!(a.focus, Focus::Explorer);
    key(&mut a, "right");
    assert!(a.explorer.rows[0].expanded);
    key(&mut a, "right");
    key(&mut a, "enter");
    assert!(a.active_editor().is_some());
    assert_eq!(a.display_path(a.active_editor().unwrap().2), "src/main.rs");
    key(&mut a, "ctrl+shift+e");
    assert_eq!(a.focus, Focus::Explorer);
    key(&mut a, "left");
    assert_eq!(a.explorer.selected, 0);
    key(&mut a, "left");
    assert!(!a.explorer.rows[0].expanded);
    key(&mut a, "end");
    key(&mut a, "pageup");
    key(&mut a, "pagedown");
    key(&mut a, "home");
    key(&mut a, "up");
    key(&mut a, "down");
    key(&mut a, "esc");
    assert_eq!(a.focus, Focus::Editor);
    key(&mut a, "ctrl+b");
    assert!(!a.ws.left.open);
    key(&mut a, "ctrl+j");
    assert!(screen(&mut a).iter().any(|l| l.contains("PROBLEMS")));
    assert!(a.open_path(&d.join("src")).is_err());
}

#[test]
fn mouse_tabs_editor_and_explorer() {
    let (mut a, d) = app("mouse");
    // Explorer: row 1 is "src" (row 0 is the header).
    click(&mut a, 3, 1);
    assert!(a.explorer.rows[0].expanded);
    click(&mut a, 3, 2); // src/main.rs
    assert_eq!(a.focus, Focus::Editor);
    a.open_path(&d.join("notes.txt")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    let pl = a.frame.panes[0].clone();
    assert_eq!(pl.tabs.len(), 2);
    let first = pl.tabs[0].clone();
    click(&mut a, first.rect.x + 1, 0);
    assert_eq!(a.ws.active_tab().unwrap().id, first.tab);

    // Click into the text: line 2, after the gutter.
    let gutter = 6;
    let x = pl.body.x + gutter + 4;
    click(&mut a, x, pl.body.y + 1);
    assert_eq!(
        a.docs[&a.active_editor().unwrap().2].char_to_line_col(cursor(&a)),
        (1, 4)
    );
    // Double click selects the word.
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        x + 1,
        pl.body.y + 1,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        x + 1,
        pl.body.y + 1,
        Mods::NONE,
    );
    let (_, tab, _) = a.active_editor().unwrap();
    assert_eq!(a.views[&tab].sel.range().len(), "println".len());
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        x,
        pl.body.y + 1,
        Mods::NONE,
    );
    // Drag selection.
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        pl.body.x + gutter,
        pl.body.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        pl.body.x + gutter + 2,
        pl.body.y,
        Mods::NONE,
    );
    assert_eq!(a.views[&tab].sel.range().len(), 2);
    mouse(&mut a, MouseKind::Up(Button::Left), 0, 0, Mods::NONE);
    // Shift-click extends.
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        pl.body.x + gutter + 5,
        pl.body.y,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    assert_eq!(a.views[&tab].sel.range().len(), 5);

    // Close via the × of the second tab (clean: closes at once).
    let second = a.frame.panes[0].tabs[1].clone();
    click(&mut a, second.close.x, second.close.y);
    assert_eq!(a.frame.panes[0].tabs.len(), 1);
    // Middle click closes too.
    let only = a.frame.panes[0].tabs[0].clone();
    mouse(
        &mut a,
        MouseKind::Down(Button::Middle),
        only.rect.x + 1,
        0,
        Mods::NONE,
    );
    assert!(a.active_editor().is_none());
}

#[test]
fn mouse_resize_and_scroll() {
    let (mut a, d) = app("resize");
    let long: String = (1..=200).map(|i| format!("line {i}\n")).collect();
    fs::write(d.join("long.txt"), long).unwrap();
    a.open_path(&d.join("long.txt")).unwrap();
    key(&mut a, "ctrl+\\");
    let div = a.frame.dividers[0];
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        div.rect.x,
        5,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        div.span.x + 20,
        5,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        div.span.x + 20,
        5,
        Mods::NONE,
    );
    assert_eq!(a.frame.panes[0].rect.w, 20);

    let handle = a.frame.left_handle.unwrap();
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        handle.x,
        3,
        Mods::NONE,
    );
    mouse(&mut a, MouseKind::Drag(Button::Left), 15, 3, Mods::NONE);
    mouse(&mut a, MouseKind::Up(Button::Left), 15, 3, Mods::NONE);
    assert_eq!(a.ws.left.size, 16);

    key(&mut a, "ctrl+j");
    let bh = a.frame.bottom_handle.unwrap();
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        bh.x + 2,
        bh.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        bh.x + 2,
        20,
        Mods::NONE,
    );
    assert_eq!(a.ws.bottom.size, 9);

    let body = a.frame.panes[1].body;
    mouse(
        &mut a,
        MouseKind::ScrollDown,
        body.x + 2,
        body.y + 2,
        Mods::NONE,
    );
    let tab =
        a.ws.pane(a.frame.panes[1].pane)
            .unwrap()
            .active_tab()
            .unwrap()
            .id;
    assert_eq!(a.views[&tab].scroll_line, 3);
    mouse(
        &mut a,
        MouseKind::ScrollUp,
        body.x + 2,
        body.y + 2,
        Mods::NONE,
    );
    assert_eq!(a.views[&tab].scroll_line, 0);
    mouse(&mut a, MouseKind::ScrollDown, 2, 5, Mods::NONE); // explorer
    key(&mut a, "pagedown");
    key(&mut a, "pagedown");
    assert!(
        a.views[&a.active_editor().unwrap().1].scroll_line > 0,
        "cursor follows page down"
    );
}

#[test]
fn palette_mouse_and_status_expiry() {
    let (mut a, _d) = app("palmouse");
    a.set_files(vec!["notes.txt".into()]);
    key(&mut a, "ctrl+p");
    let rect = a.palette.as_ref().unwrap().rect;
    mouse(
        &mut a,
        MouseKind::ScrollDown,
        rect.x + 2,
        rect.y + 2,
        Mods::NONE,
    );
    click(&mut a, rect.x + 3, rect.y + 2);
    assert!(a.palette.is_none());
    assert!(a.active_editor().is_some());
    key(&mut a, "ctrl+p");
    click(&mut a, 1, H - 2);
    assert!(a.palette.is_none(), "backdrop click closes");
    a.handle(InputEvent::Paste("not\nhere".into()));
    key(&mut a, "ctrl+p");
    a.handle(InputEvent::Paste("no\ntes".into()));
    assert_eq!(a.palette.as_ref().unwrap().palette.query, "no tes");
    key(&mut a, "ctrl+backspace");
    assert_eq!(a.palette.as_ref().unwrap().palette.query, "");
    key(&mut a, "ctrl+q");
    assert!(!a.should_quit, "the earlier paste left notes.txt dirty");
    key(&mut a, "ctrl+q");
    assert!(a.should_quit, "global keys still work in the palette");
    key(&mut a, "ctrl+s");
    assert!(a.status.is_some());
    assert!(!a.tick(std::time::Instant::now()));
    assert!(a.tick(std::time::Instant::now() + std::time::Duration::from_secs(6)));
}

#[test]
fn syntax_highlighting_renders_and_follows_edits() {
    use crate::theme;
    use clycody_syntax::Highlight;
    let (mut a, d) = app("syntax");
    a.open_path(&d.join("src/main.rs")).unwrap();
    let fg_at = |a: &mut App, x: u16, y: u16| {
        let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
        t.draw(|f| {
            a.prepare(Rect::new(0, 0, W, H));
            view::render(f, a);
        })
        .unwrap();
        t.backend().buffer()[(x, y)].fg
    };
    let body = a.frame.panes[0].body;
    let x0 = body.x + 6; // gutter for a short file
    let row: String = screen(&mut a)[1]
        .chars()
        .skip(x0 as usize)
        .take(2)
        .collect();
    assert_eq!(row, "fn");
    let kw = theme::syntax(Highlight::Keyword).fg.unwrap();
    assert_eq!(fg_at(&mut a, x0, body.y), kw, "`fn` is a keyword");
    assert!(screen(&mut a)[H as usize - 1].contains("Rust"));
    // Turn line 1 into a comment: the incremental tree must follow.
    key(&mut a, "ctrl+home");
    typ(&mut a, "// ");
    let comment = theme::syntax(Highlight::Comment).fg.unwrap();
    assert_eq!(fg_at(&mut a, x0 + 3, body.y), comment);
    key(&mut a, "ctrl+z");
    key(&mut a, "ctrl+z");
    assert_eq!(fg_at(&mut a, x0, body.y), kw, "undo re-parses from scratch");
    a.open_path(&d.join("notes.txt")).unwrap();
    assert!(screen(&mut a)[H as usize - 1].contains("Plain Text"));
}

#[test]
fn lsp_sync_and_diagnostics() {
    use crate::app::LSP_DEBOUNCE;
    use crate::theme;
    use clycody_lsp::{
        Diagnostic, LspCommand, LspEvent, Position, PositionEncoding, Range, Severity,
    };
    use std::time::Instant;

    let (mut a, d) = app("lsp");
    a.open_path(&d.join("notes.txt")).unwrap();
    assert!(a.io_out.is_empty(), "plain text has no server");
    a.open_path(&d.join("src/main.rs")).unwrap();
    let open = a.io_out.remove(0);
    assert_eq!(open.language_id, "rust");
    assert!(
        matches!(&open.cmd, LspCommand::DidOpen { language_id, version: 0, text, .. }
        if language_id == "rust" && text.starts_with("fn main"))
    );

    // Typing is debounced into one full-text didChange.
    typ(&mut a, "xy");
    assert!(a.io_out.is_empty());
    let deadline = a.next_deadline().unwrap();
    assert!(deadline <= Instant::now() + LSP_DEBOUNCE);
    a.flush_lsp(Instant::now());
    assert!(a.io_out.is_empty(), "not due yet");
    a.flush_lsp(deadline);
    assert!(
        matches!(&a.io_out[..], [r] if matches!(&r.cmd, LspCommand::DidChange { version: 2, text, .. } if text.starts_with("xyfn")))
    );
    a.io_out.clear();
    // Saving flushes a pending change first, then didSave.
    typ(&mut a, "z");
    key(&mut a, "ctrl+s");
    let cmds: Vec<_> = a.io_out.drain(..).map(|r| r.cmd).collect();
    assert!(
        matches!(
            &cmds[..],
            [LspCommand::DidChange { .. }, LspCommand::DidSave { .. }]
        ),
        "{cmds:?}"
    );
    assert!(a.next_deadline().is_none());

    // Diagnostics: "xyzfn main() {" — flag `main` (utf-16 cols 6..10) and line 2.
    let path = d.join("src/main.rs");
    let diag = |sl, sc, el, ec, severity: Severity, message: &str| Diagnostic {
        range: Range {
            start: Position {
                line: sl,
                character: sc,
            },
            end: Position {
                line: el,
                character: ec,
            },
        },
        severity,
        message: message.into(),
        source: Some("rustc".into()),
        code: None,
    };
    a.handle_lsp(LspEvent::Ready {
        language_id: "rust".into(),
        server: "fake-analyzer".into(),
        encoding: PositionEncoding::Utf16,
        completion_triggers: None,
    });
    a.handle_lsp(LspEvent::Diagnostics {
        path: path.clone(),
        version: Some(3),
        diagnostics: vec![
            diag(1, 4, 1, 12, Severity::Warning, "unused macro\nmore detail"),
            diag(0, 6, 0, 10, Severity::Error, "mismatched types"),
        ],
        encoding: PositionEncoding::Utf16,
    });
    let (_, _, doc) = a.active_editor().unwrap();
    assert_eq!(a.diag_counts(doc), (1, 1));
    let list = &a.diagnostics[&doc];
    assert_eq!(
        (list[0].line, list[0].col, list[0].range.len()),
        (0, 6, 4),
        "sorted by position"
    );

    // Rendering: underline + gutter dot + status counts.
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| {
        a.prepare(Rect::new(0, 0, W, H));
        view::render(f, &a);
    })
    .unwrap();
    let buf = t.backend().buffer().clone();
    let body = a.frame.panes[0].body;
    let cell = &buf[(body.x + 6 + 6, body.y)];
    assert!(cell.modifier.contains(ratatui::style::Modifier::UNDERLINED));
    assert_eq!(
        cell.underline_color,
        theme::severity(Severity::Error).fg.unwrap()
    );
    assert_eq!(buf[(body.x + 3, body.y)].symbol(), "●");
    let s = screen(&mut a);
    assert!(
        s[H as usize - 1].contains("✖ 1 ⚠ 1"),
        "{}",
        s[H as usize - 1]
    );
    assert!(s[H as usize - 1].contains("fake-analyzer"));

    // F8 walks problems and shows the message; the cursor message stays in the status bar.
    key(&mut a, "ctrl+home");
    key(&mut a, "f8");
    assert_eq!(cursor(&a), 6);
    a.status = None;
    let line = screen(&mut a)[H as usize - 1].clone();
    assert!(line.contains("✖ mismatched"), "{line}");
    key(&mut a, "f8");
    assert_eq!(a.docs[&doc].char_to_line_col(cursor(&a)), (1, 4));
    key(&mut a, "f8");
    assert_eq!(cursor(&a), 6, "wraps around");
    key(&mut a, "shift+f8");
    assert_eq!(a.docs[&doc].char_to_line_col(cursor(&a)), (1, 4));

    // Problems panel lists both and clicking a row jumps there.
    key(&mut a, "ctrl+j");
    let s = screen(&mut a);
    assert!(
        s.iter()
            .any(|l| l.contains("PROBLEMS") && l.contains("✖ 1  ⚠ 1"))
    );
    assert!(
        s.iter()
            .any(|l| l.contains("src/main.rs:1:7  mismatched types [rustc]")),
        "{s:?}"
    );
    let dock = a.frame.bottom_dock.unwrap();
    click(&mut a, dock.x + 4, dock.y + 1);
    assert_eq!(cursor(&a), 6);
    assert_eq!(a.problem_selected, 0);

    // Other events and clearing.
    a.handle_lsp(LspEvent::Status {
        language_id: "rust".into(),
        message: "Indexing".into(),
    });
    assert_eq!(a.lsp_status.as_deref(), Some("Indexing"));
    a.handle_lsp(LspEvent::Status {
        language_id: "rust".into(),
        message: String::new(),
    });
    assert_eq!(
        a.lsp_status.as_deref(),
        Some("fake-analyzer"),
        "idle shows the server"
    );
    a.handle_lsp(LspEvent::Status {
        language_id: "rust".into(),
        message: "Indexing".into(),
    });
    a.handle_lsp(LspEvent::Unavailable {
        language_id: "toml".into(),
        command: "taplo".into(),
        error: "nf".into(),
    });
    assert!(a.status.as_ref().unwrap().text.contains("taplo not found"));
    a.handle_lsp(LspEvent::Diagnostics {
        path: d.join("elsewhere.rs"),
        version: None,
        diagnostics: vec![],
        encoding: PositionEncoding::Utf16,
    });
    a.handle_lsp(LspEvent::Diagnostics {
        path,
        version: Some(4),
        diagnostics: vec![],
        encoding: PositionEncoding::Utf32,
    });
    assert!(a.diagnostics.is_empty());
    assert!(
        screen(&mut a)
            .iter()
            .any(|l| l.contains("No problems detected (Indexing)."))
    );
    a.handle_lsp(LspEvent::Exited {
        language_id: "rust".into(),
        error: None,
    });
    assert!(a.lsp_status.is_none());
    a.handle_lsp(LspEvent::Exited {
        language_id: "rust".into(),
        error: Some("boom".into()),
    });
    assert!(
        a.status
            .as_ref()
            .is_some_and(|s| s.warn && s.text.contains("stopped: boom"))
    );
    a.status = None;
    key(&mut a, "f8");
    assert!(a.status.as_ref().unwrap().text.contains("No problems"));

    // Undo marks the doc changed; closing sends didClose.
    key(&mut a, "ctrl+z");
    assert!(a.next_deadline().is_some());
    a.io_out.clear();
    key(&mut a, "ctrl+w");
    key(&mut a, "ctrl+w");
    assert!(
        a.io_out
            .iter()
            .any(|r| matches!(r.cmd, LspCommand::DidClose { .. }))
    );
}

fn load(d: &std::path::Path, user: &str) -> clycody_config::Loaded {
    let file = d.join("user.toml");
    fs::write(&file, user).unwrap();
    clycody_config::ConfigSources::with_file(&file, d, &[])
        .unwrap()
        .load()
}

pub(crate) fn status(a: &App) -> (String, bool) {
    let s = a.status.as_ref().expect("a status message");
    (s.text.clone(), s.warn)
}

#[test]
fn config_reload_applies_live() {
    let (mut a, d) = app("config");
    a.open_path(&d.join("notes.txt")).unwrap();
    a.reload_config(load(
        &d,
        r#"
[editor]
tab_size = 2
scroll_lines = 1
[layout]
left_dock_width = 40
bottom_dock_height = 6
[[keymap.overrides]]
scope = "global"
chord = "f5"
action = "dock.toggle_bottom"
"#,
    ));
    assert_eq!(status(&a), ("Settings reloaded".into(), false));
    key(&mut a, "tab");
    assert!(active_text(&a).starts_with("  alpha"));
    key(&mut a, "f5");
    assert_eq!(a.frame.left_dock.unwrap().w, 39);
    assert_eq!(a.frame.bottom_dock.unwrap().h, 5);

    // A dock resized by hand keeps its size when other settings change.
    a.ws.left.size = 33;
    a.reload_config(load(
        &d,
        "[editor]\ninsert_spaces = false\n[layout]\nleft_dock_width = 40",
    ));
    assert_eq!(a.ws.left.size, 33);
    assert_eq!(a.ws.bottom.size, 10, "removed settings return to default");
    key(&mut a, "tab");
    assert!(active_text(&a).starts_with("  \talpha"));
    let was_open = a.ws.bottom.open;
    key(&mut a, "f5");
    assert_eq!(a.ws.bottom.open, was_open, "removed override is gone");
}

#[test]
fn broken_reload_keeps_the_last_good_config() {
    let (mut a, d) = app("config-bad");
    a.configure(load(&d, "[editor]\ntab_size = 2"));
    assert!(a.status.is_none(), "a clean start is silent");
    a.reload_config(load(&d, "[editor]\ntab_size = 99"));
    assert_eq!(a.cfg.tab_width, 2);
    let (text, warn) = status(&a);
    assert!(warn && text.contains("User config:2:12"), "{text}");
}

#[test]
fn startup_reports_config_problems() {
    let (mut a, d) = app("config-start");
    a.configure(load(&d, "nope"));
    let (text, warn) = status(&a);
    assert!(warn && text.contains("User config:1:"), "{text}");
}

#[test]
fn server_changes_ask_for_a_restart() {
    let (mut a, d) = app("config-lsp");
    a.configure(load(&d, "[lsp.rust]\ncommand = \"ra-one\""));
    a.reload_config(load(&d, "[lsp.rust]\ncommand = \"ra-two\""));
    assert!(status(&a).0.contains("restart"), "{:?}", a.status);
    // Going back to what is running needs no restart.
    a.reload_config(load(
        &d,
        "[lsp.rust]\ncommand = \"ra-one\"\ndebounce_ms = 5000",
    ));
    assert_eq!(status(&a).0, "Settings reloaded");
    // The debounce is live.
    a.open_path(&d.join("src/main.rs")).unwrap();
    typ(&mut a, "x");
    let wait = a.next_deadline().unwrap() - std::time::Instant::now();
    assert!(wait > std::time::Duration::from_secs(4), "{wait:?}");
}

/// Opens `src/main.rs` (cursor on `main`) and runs `chord`; returns the request sent.
fn ask(a: &mut App, chord: &str) -> clycody_lsp::Request {
    a.io_out.clear();
    key(a, chord);
    match a.io_out.pop().map(|r| r.cmd) {
        Some(clycody_lsp::LspCommand::Request(r)) => r,
        other => panic!("expected a request, got {other:?}"),
    }
}

fn answer(a: &mut App, id: u64, result: Result<clycody_lsp::Reply, String>) {
    a.handle_lsp(clycody_lsp::LspEvent::Response { id, result });
    a.prepare(Rect::new(0, 0, W, H));
}

fn places(list: &[(PathBuf, u32, u32, &str)]) -> Result<clycody_lsp::Reply, String> {
    let locations = list
        .iter()
        .map(|(path, line, character, preview)| {
            let start = clycody_lsp::Position {
                line: *line,
                character: *character,
            };
            clycody_lsp::Location {
                path: path.clone(),
                range: clycody_lsp::Range { start, end: start },
                preview: Some(preview.to_string()),
            }
        })
        .collect();
    Ok(clycody_lsp::Reply::Locations {
        locations,
        encoding: clycody_lsp::PositionEncoding::Utf16,
    })
}

fn nav_app(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    fs::write(d.join("src/util.rs"), "// 😀\nfn a() {} // 😀 b\n").unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    for _ in 0..3 {
        key(&mut a, "right");
    }
    (a, d)
}

#[test]
fn goto_definition_jumps_and_goes_back() {
    let (mut a, d) = nav_app("nav-def");
    typ(&mut a, "x");
    a.io_out.clear();
    key(&mut a, "f12");
    let cmds: Vec<_> = a.io_out.drain(..).map(|r| r.cmd).collect();
    let [
        clycody_lsp::LspCommand::DidChange { .. },
        clycody_lsp::LspCommand::Request(r),
    ] = &cmds[..]
    else {
        panic!("the server must see the edit first: {cmds:?}");
    };
    assert_eq!(r.kind, clycody_lsp::RequestKind::Definition);
    assert_eq!((r.line, r.col), (0, 4));
    assert_eq!(r.line_text, "fn xmain() {");

    // UTF-16 column 16 is char 15: the emoji counts twice.
    answer(&mut a, r.id, places(&[(d.join("src/util.rs"), 1, 16, "")]));
    assert!(active_text(&a).starts_with("// 😀"));
    let (_, _, doc) = a.active_editor().unwrap();
    assert_eq!(a.docs[&doc].char_to_line_col(cursor(&a)), (1, 15));

    key(&mut a, "alt+-");
    assert!(active_text(&a).starts_with("fn xmain"));
    assert_eq!(cursor(&a), 4);
    key(&mut a, "alt+-");
    assert_eq!(status(&a).0, "No previous location");
}

#[test]
fn late_or_failed_answers_do_not_move_the_cursor() {
    let (mut a, d) = nav_app("nav-stale");
    let target = || places(&[(d.join("src/util.rs"), 0, 0, "")]);
    let first = ask(&mut a, "f12");
    let second = ask(&mut a, "f12");
    answer(&mut a, first.id, target());
    assert_eq!(cursor(&a), 3, "superseded request");
    key(&mut a, "right");
    answer(&mut a, second.id, target());
    assert_eq!(cursor(&a), 4, "the cursor moved on");
    assert!(active_text(&a).starts_with("fn main"));

    let r = ask(&mut a, "f12");
    answer(&mut a, r.id, places(&[]));
    assert_eq!(status(&a).0, "No definition found");
    let r = ask(&mut a, "alt+i");
    answer(&mut a, r.id, Err("boom".into()));
    assert_eq!(status(&a), ("boom".into(), true));
    let r = ask(&mut a, "alt+i");
    answer(
        &mut a,
        r.id,
        Ok(clycody_lsp::Reply::Hover(Some("ok".into()))),
    );
    assert!(a.status.is_none(), "an answer clears the old error");
    key(&mut a, "esc");

    a.open_path(&d.join("notes.txt")).unwrap();
    a.io_out.clear();
    key(&mut a, "f12");
    assert!(a.io_out.is_empty());
    assert!(status(&a).0.contains("No language server"));
}

#[test]
fn references_fill_a_keyboard_driven_panel() {
    let (mut a, d) = nav_app("nav-refs");
    let (main, util) = (d.join("src/main.rs"), d.join("src/util.rs"));
    let r = ask(&mut a, "shift+f12");
    assert_eq!(r.kind, clycody_lsp::RequestKind::References);
    let mut list = vec![
        (main.clone(), 1, 4, "stale text on disk"),
        (util.clone(), 1, 3, "fn a() {} // 😀 b"),
    ];
    list.extend((0..30).map(|_| (util.clone(), 0, 0, "// filler")));
    answer(&mut a, r.id, places(&list));
    assert_eq!(a.focus, Focus::Panel);
    let s = screen(&mut a);
    let has = |s: &[String], t: &str| s.iter().any(|l| l.contains(t));
    assert!(has(&s, "PROBLEMS") && has(&s, "REFERENCES 32"), "{s:?}");
    assert!(
        has(&s, "src/main.rs:2:5  println!(\"hi\");"),
        "open buffers win over the disk: {s:?}"
    );
    assert!(has(&s, "src/util.rs:2:4  fn a() {}"));

    // The selection scrolls into view.
    key(&mut a, "end");
    let dock = a.frame.bottom_dock.unwrap();
    let last = &screen(&mut a)[dock.bottom() as usize - 1];
    assert!(last.contains("// filler"), "{last}");
    assert!(!has(&screen(&mut a), "src/main.rs:2:5"));
    key(&mut a, "home");
    key(&mut a, "down");
    key(&mut a, "enter");
    assert_eq!(a.focus, Focus::Editor);
    assert!(active_text(&a).starts_with("// 😀"));

    // Clicking a row works too, and so does the header.
    click(&mut a, dock.x + 4, dock.y + 1);
    assert!(active_text(&a).starts_with("fn main"));
    click(&mut a, dock.x + 2, dock.y);
    assert!(has(&screen(&mut a), "No problems detected"));
    assert_eq!(a.focus, Focus::Panel);
    key(&mut a, "esc");
    assert_eq!(a.focus, Focus::Editor);

    // Pane focus reaches the panel; hiding it returns to the editor.
    key(&mut a, "alt+down");
    assert_eq!(a.focus, Focus::Panel);
    key(&mut a, "alt+up");
    assert_eq!(a.focus, Focus::Editor);
    key(&mut a, "alt+down");
    key(&mut a, "ctrl+j");
    assert_eq!(a.focus, Focus::Editor);
}

#[test]
fn several_definitions_open_the_panel() {
    let (mut a, d) = nav_app("nav-many");
    let util = d.join("src/util.rs");
    let r = ask(&mut a, "f12");
    answer(
        &mut a,
        r.id,
        places(&[(util.clone(), 0, 0, "x"), (util, 1, 0, "y")]),
    );
    assert!(screen(&mut a).iter().any(|l| l.contains("DEFINITIONS 2")));
    assert!(active_text(&a).starts_with("fn main"));
}

#[test]
fn hover_popup_wraps_scrolls_and_closes() {
    let (mut a, _) = nav_app("nav-hover");
    let show = |a: &mut App, text: &str| {
        let r = ask(a, "alt+i");
        answer(a, r.id, Ok(clycody_lsp::Reply::Hover(Some(text.into()))));
    };
    let shows = |a: &mut App, t: &str| screen(a).iter().any(|l| l.contains(t));

    show(&mut a, "fn main()\n\n\tindented");
    let s = screen(&mut a);
    assert!(s[2].contains("┌") && s[3].contains("│ fn main()"), "{s:?}");
    assert!(shows(&mut a, "    indented"));
    key(&mut a, "esc");
    assert!(!shows(&mut a, "indented"));
    assert_eq!(a.focus, Focus::Editor);

    // Long text wraps at words and scrolls with the keyboard and the wheel.
    let long = format!("{}\n{}THE END", "word ".repeat(40), "line\n".repeat(30));
    show(&mut a, &long);
    let rect = a.hover.as_ref().unwrap().rect;
    assert!(rect.right() <= W && rect.bottom() < H);
    assert!(!shows(&mut a, "THE END"));
    for _ in 0..5 {
        key(&mut a, "pagedown");
    }
    assert!(shows(&mut a, "THE END"));
    for _ in 0..30 {
        mouse(
            &mut a,
            MouseKind::ScrollUp,
            rect.x + 2,
            rect.y + 2,
            Mods::NONE,
        );
    }
    assert!(shows(&mut a, "word word"));

    // Clicks inside keep it, typing closes it and still types.
    click(&mut a, rect.x + 2, rect.y + 2);
    assert!(a.hover.is_some());
    typ(&mut a, "z");
    assert!(a.hover.is_none());
    assert!(active_text(&a).starts_with("fn zmain"));
    show(&mut a, "bye");
    click(&mut a, 2, 5);
    assert!(a.hover.is_none());
}

#[test]
fn ctrl_click_goes_to_the_definition() {
    let (mut a, _) = nav_app("nav-click");
    a.io_out.clear();
    let body = a.frame.panes[0].body;
    let ctrl = MouseKind::Down(Button::Left);
    mouse(&mut a, ctrl, body.x + 6 + 5, body.y, Mods::CTRL);
    assert!(matches!(
        &a.io_out[..],
        [r] if matches!(&r.cmd, clycody_lsp::LspCommand::Request(q) if q.col == 5)
    ));
}

fn completion_ready(a: &mut App, triggers: Option<Vec<char>>) {
    a.handle_lsp(clycody_lsp::LspEvent::Ready {
        language_id: "rust".into(),
        server: "fake-analyzer".into(),
        encoding: clycody_lsp::PositionEncoding::Utf16,
        completion_triggers: triggers,
    });
}

fn completion_reply(
    items: Vec<clycody_lsp::CompletionItem>,
    incomplete: bool,
) -> Result<clycody_lsp::Reply, String> {
    Ok(clycody_lsp::Reply::Completion {
        items,
        incomplete,
        encoding: clycody_lsp::PositionEncoding::Utf16,
    })
}

fn suggestion(label: &str, kind: u8, detail: Option<&str>) -> clycody_lsp::CompletionItem {
    clycody_lsp::CompletionItem {
        label: label.into(),
        kind,
        detail: detail.map(str::to_string),
        filter_text: label.into(),
        sort_text: label.into(),
        insert_text: label.into(),
        ..Default::default()
    }
}

/// The last completion request in `io_out`, if any.
fn completion_request(a: &mut App) -> Option<clycody_lsp::Request> {
    let found = a.io_out.iter().rev().find_map(|r| match &r.cmd {
        clycody_lsp::LspCommand::Request(req)
            if matches!(req.kind, clycody_lsp::RequestKind::Completion { .. }) =>
        {
            Some(req.clone())
        }
        _ => None,
    });
    a.io_out.clear();
    found
}

#[test]
fn completion_popup_filters_and_inserts() {
    use clycody_lsp::{Position, Range, RequestKind};
    let (mut a, d) = app("complete");
    a.open_path(&d.join("src/main.rs")).unwrap();
    completion_ready(&mut a, Some(vec!['.', ':']));
    key(&mut a, "ctrl+end");
    a.io_out.clear();

    // The first char of a word asks; later ones only filter.
    typ(&mut a, "p");
    let req = completion_request(&mut a).expect("asked on the first char");
    assert_eq!(req.kind, RequestKind::Completion { trigger: None });
    assert_eq!((req.line, req.col), (3, 1));
    typ(&mut a, "r");
    assert!(completion_request(&mut a).is_none());
    assert!(a.completion.is_some(), "waiting for the answer");

    let mut println = suggestion("println!", 15, Some("macro"));
    println.range = Some(Range {
        start: Position {
            line: 3,
            character: 0,
        },
        end: Position {
            line: 3,
            character: 1,
        },
    });
    println.additional_edits = vec![(Range::default(), "use std::fmt;\n".into())];
    let items = vec![
        suggestion("print!", 15, None),
        println,
        suggestion("proc_macro", 9, Some("crate proc_macro")),
        suggestion("Vec", 22, Some("struct Vec<T>")),
    ];
    answer(&mut a, req.id, completion_reply(items, false));
    let c = a.completion.as_ref().unwrap();
    assert_eq!(c.shown.len(), 3, "Vec does not match \"pr\"");
    let s = screen(&mut a);
    let popup: Vec<&String> = s.iter().filter(|l| l.contains("proc_macro")).collect();
    assert_eq!(popup.len(), 1, "{s:#?}");
    assert!(
        popup[0].contains("mod") && popup[0].contains("crate proc_macro"),
        "{}",
        popup[0]
    );
    // Directly below the word, label aligned with it.
    let rect = a.completion.as_ref().unwrap().rect;
    let body = a.frame.panes[0].body;
    assert_eq!(rect.y, body.y + 4);
    let gutter = crate::editor::gutter_width(5);
    let label_x = rect.x + 1 + crate::completion::TAG_WIDTH as u16;
    assert_eq!(
        label_x,
        body.x + gutter,
        "label column starts where the word does"
    );
    assert!(
        s[(rect.y + 1) as usize]
            .chars()
            .skip(label_x as usize)
            .collect::<String>()
            .starts_with("print!")
    );

    // Up/Down wrap; typing re-filters and resets the selection.
    key(&mut a, "up");
    assert_eq!(a.completion.as_ref().unwrap().selected, 2);
    key(&mut a, "down");
    key(&mut a, "down");
    assert_eq!(a.completion.as_ref().unwrap().selected, 1);
    typ(&mut a, "i");
    let c = a.completion.as_ref().unwrap();
    assert_eq!((c.shown.len(), c.selected), (2, 0));
    key(&mut a, "down");
    key(&mut a, "enter");
    assert!(a.completion.is_none());
    assert_eq!(
        active_text(&a),
        "use std::fmt;\nfn main() {\n    println!(\"hi\");\n}\nprintln!"
    );
    assert_eq!(
        cursor(&a),
        active_text(&a).chars().count(),
        "cursor after the inserted text"
    );
    // One undo removes the whole completion.
    key(&mut a, "ctrl+z");
    assert_eq!(
        active_text(&a),
        "fn main() {\n    println!(\"hi\");\n}\npri"
    );

    // A trigger character asks with the trigger; a non-word char closes.
    a.io_out.clear();
    typ(&mut a, ".");
    let req = completion_request(&mut a).expect("asked on '.'");
    assert_eq!(req.kind, RequestKind::Completion { trigger: Some('.') });
    answer(
        &mut a,
        req.id,
        completion_reply(vec![suggestion("len", 2, None)], false),
    );
    assert!(a.completion.is_some());
    typ(&mut a, "(");
    assert!(a.completion.is_none(), "'(' is not part of a word");

    // Esc closes; Enter then types a newline as usual.
    key(&mut a, "ctrl+space");
    let req = completion_request(&mut a).expect("Ctrl+Space asks");
    answer(
        &mut a,
        req.id,
        completion_reply(vec![suggestion("abc", 6, None)], false),
    );
    assert!(a.completion.is_some(), "empty word shows everything");
    key(&mut a, "esc");
    assert!(a.completion.is_none());

    // Mouse: clicking a row inserts it.
    key(&mut a, "ctrl+space");
    let req = completion_request(&mut a).unwrap();
    answer(
        &mut a,
        req.id,
        completion_reply(
            vec![suggestion("first", 6, None), suggestion("second", 6, None)],
            false,
        ),
    );
    screen(&mut a);
    let rect = a.completion.as_ref().unwrap().rect;
    click(&mut a, rect.x + 8, rect.y + 2);
    assert!(
        active_text(&a).ends_with("pri.(second"),
        "{}",
        active_text(&a)
    );

    // Answers for an old session are ignored; empty manual answers say so.
    key(&mut a, "ctrl+space");
    let old = completion_request(&mut a).unwrap();
    key(&mut a, "esc");
    answer(
        &mut a,
        old.id,
        completion_reply(vec![suggestion("zzz", 6, None)], false),
    );
    assert!(a.completion.is_none());
    key(&mut a, "ctrl+space");
    let req = completion_request(&mut a).unwrap();
    answer(&mut a, req.id, completion_reply(vec![], false));
    assert!(a.completion.is_none());
    assert!(a.status.as_ref().unwrap().text.contains("No suggestions"));
}

#[test]
fn completion_respects_config_and_server() {
    let (mut a, d) = app("complete-cfg");
    a.open_path(&d.join("src/main.rs")).unwrap();
    key(&mut a, "ctrl+end");
    // Server not ready yet: nothing is asked while typing.
    typ(&mut a, "a");
    assert!(completion_request(&mut a).is_none());
    // A server without completion support.
    completion_ready(&mut a, None);
    typ(&mut a, " b");
    assert!(completion_request(&mut a).is_none());
    key(&mut a, "ctrl+space");
    assert!(completion_request(&mut a).is_none());
    assert!(
        a.status
            .as_ref()
            .unwrap()
            .text
            .contains("does not complete")
    );
    // Auto-complete off: only Ctrl+Space asks.
    completion_ready(&mut a, Some(vec!['.']));
    a.cfg.auto_complete = false;
    typ(&mut a, " c.");
    assert!(completion_request(&mut a).is_none());
    key(&mut a, "ctrl+space");
    assert!(completion_request(&mut a).is_some());
    // Incomplete lists are asked again as the word grows.
    a.cfg.auto_complete = true;
    typ(&mut a, " x");
    let req = completion_request(&mut a).unwrap();
    answer(
        &mut a,
        req.id,
        completion_reply(
            vec![suggestion("xa", 6, None), suggestion("xyz", 6, None)],
            true,
        ),
    );
    typ(&mut a, "y");
    let again = completion_request(&mut a).expect("incomplete list asks again");
    assert_ne!(again.id, req.id);
    let c = a.completion.as_ref().unwrap();
    assert_eq!(c.shown.len(), 1, "the old list stays filtered meanwhile");
    // Leaving the word closes the popup.
    key(&mut a, "home");
    assert!(a.completion.is_none());
}

const FOLD_SRC: &str = "fn main() {\n    let v = vec![\n        1,\n    ];\n    if v.is_empty() {\n        println!(\"empty\");\n    }\n}\n\nstruct S {\n    a: i32,\n}\n";

fn fold_app(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    fs::write(d.join("src/fold.rs"), FOLD_SRC).unwrap();
    a.open_path(&d.join("src/fold.rs")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    (a, d)
}

fn line_of_cursor(a: &App) -> usize {
    let (_, _, doc) = a.active_editor().unwrap();
    a.docs[&doc].char_to_line_col(cursor(a)).0
}

/// Text rows of the editor (after the gutter), first `n`.
fn editor_rows(a: &mut App, n: usize) -> Vec<String> {
    let s = screen(a);
    let body = a.frame.panes[0].body;
    (0..n)
        .map(|r| {
            s[body.y as usize + r]
                .chars()
                .skip(body.x as usize)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn folding_hides_skips_and_follows_edits() {
    let (mut a, _) = fold_app("fold");
    let (_, tab, _) = a.active_editor().unwrap();
    let regions: Vec<(usize, usize)> = a
        .folds(tab)
        .unwrap()
        .regions()
        .iter()
        .map(|r| (r.start_line, r.end_line))
        .collect();
    assert_eq!(regions, vec![(0, 6), (1, 2), (4, 5), (9, 10)]);
    let rows = editor_rows(&mut a, 3);
    assert!(rows[0].starts_with("  1 ▾ fn main() {"), "{rows:?}");
    assert!(
        rows[2].starts_with("  3   "),
        "no marker on plain lines: {rows:?}"
    );

    // Fold at the cursor; the closing brace stays, the rest moves up.
    key(&mut a, "alt+z");
    let rows = editor_rows(&mut a, 3);
    assert_eq!(rows[0], "  1 ▸ fn main() { ⋯", "{rows:?}");
    assert!(rows[1].starts_with("  8   }"), "{rows:?}");
    assert!(rows[2].starts_with("  9"), "{rows:?}");

    // Up/Down skip the hidden lines and keep the column.
    key(&mut a, "right");
    key(&mut a, "down");
    assert_eq!(line_of_cursor(&a), 7);
    key(&mut a, "up");
    assert_eq!(
        (line_of_cursor(&a), cursor(&a)),
        (0, 1),
        "back on the header, same column"
    );

    // A click below the fold lands on the line shown there.
    let body = a.frame.panes[0].body;
    click(&mut a, body.x + 7, body.y + 1);
    assert_eq!(line_of_cursor(&a), 7);

    // Lines added above move the fold with them.
    key(&mut a, "ctrl+home");
    key(&mut a, "enter");
    let rows = editor_rows(&mut a, 3);
    assert!(rows[1].starts_with("  2 ▸ fn main() { ⋯"), "{rows:?}");
    assert!(rows[2].starts_with("  9   }"), "{rows:?}");
    // Undo changes the line count, so folds open (positions are unknown).
    key(&mut a, "ctrl+z");
    assert!(!a.folds(tab).unwrap().any_collapsed());

    // Toggling inside a block folds the innermost one and moves to its header.
    key(&mut a, "ctrl+home");
    key(&mut a, "down");
    key(&mut a, "down");
    key(&mut a, "down");
    key(&mut a, "down");
    key(&mut a, "down"); // line 5, inside `if`
    key(&mut a, "alt+z");
    assert_eq!(line_of_cursor(&a), 4);
    assert!(a.folds(tab).unwrap().is_hidden(5));
    // The gutter marker toggles it back.
    let marker = body.x + crate::editor::gutter_width(12) - 2;
    click(&mut a, marker, body.y + 4);
    assert!(!a.folds(tab).unwrap().any_collapsed());
    assert_eq!(line_of_cursor(&a), 4, "the click did not move the cursor");

    // Fold all keeps the cursor visible; moving into hidden text unfolds it.
    key(&mut a, "alt+shift+f");
    assert_eq!(line_of_cursor(&a), 0, "moved to the outermost header");
    let rows = editor_rows(&mut a, 4);
    assert!(
        rows[1].starts_with("  8   }") && rows[3].starts_with(" 10 ▸ struct S {"),
        "{rows:?}"
    );
    key(&mut a, "ctrl+end");
    assert!(!a.folds(tab).unwrap().is_hidden(line_of_cursor(&a)));
    key(&mut a, "alt+shift+u");
    assert!(!a.folds(tab).unwrap().any_collapsed());

    // The wheel scrolls visible lines.
    key(&mut a, "ctrl+home");
    key(&mut a, "alt+z");
    a.cfg.scroll_lines = 1;
    mouse(
        &mut a,
        MouseKind::ScrollDown,
        body.x + 10,
        body.y + 2,
        Mods::NONE,
    );
    assert_eq!(
        a.views[&tab].scroll_line, 7,
        "one wheel notch skips the fold"
    );
    mouse(
        &mut a,
        MouseKind::ScrollUp,
        body.x + 10,
        body.y + 2,
        Mods::NONE,
    );
    assert_eq!(a.views[&tab].scroll_line, 0);
}

#[test]
fn fold_modes() {
    use clycody_config::FoldMode;
    let (mut a, d) = fold_app("fold-modes");
    let (_, tab, _) = a.active_editor().unwrap();
    a.cfg.fold_mode = FoldMode::Off;
    a.prepare(Rect::new(0, 0, W, H));
    assert!(a.folds(tab).unwrap().regions().is_empty());
    assert!(!editor_rows(&mut a, 1)[0].contains('▾'));
    key(&mut a, "alt+z");
    assert!(a.status.as_ref().unwrap().text.contains("Nothing to fold"));
    // Indentation: the closing brace has the header's indent, so it stays out.
    a.cfg.fold_mode = FoldMode::Indent;
    a.prepare(Rect::new(0, 0, W, H));
    let regions: Vec<(usize, usize)> = a
        .folds(tab)
        .unwrap()
        .regions()
        .iter()
        .map(|r| (r.start_line, r.end_line))
        .collect();
    assert_eq!(regions, vec![(0, 6), (1, 2), (4, 5), (9, 10)]);
    // Plain text falls back to indentation in auto mode.
    a.cfg.fold_mode = FoldMode::Auto;
    fs::write(d.join("notes.txt"), "todo:\n  one\n  two\ndone\n").unwrap();
    a.open_path(&d.join("notes.txt")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    let (_, tab, _) = a.active_editor().unwrap();
    let regions: Vec<(usize, usize)> = a
        .folds(tab)
        .unwrap()
        .regions()
        .iter()
        .map(|r| (r.start_line, r.end_line))
        .collect();
    assert_eq!(regions, vec![(0, 2)]);
}

#[test]
fn large_documents_shift_folds_until_typing_pauses() {
    let (mut a, d) = app("fold-large");
    let body: String = (0..2500)
        .map(|i| format!("    let x{i} = {i};\n"))
        .collect();
    fs::write(
        d.join("src/big.rs"),
        format!("fn main() {{\n{body}}}\n\nfn tail() {{\n    t();\n}}\n"),
    )
    .unwrap();
    a.open_path(&d.join("src/big.rs")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    let (_, tab, _) = a.active_editor().unwrap();
    key(&mut a, "ctrl+end");
    key(&mut a, "up");
    key(&mut a, "up");
    key(&mut a, "up");
    key(&mut a, "alt+z"); // folds `fn tail` (line 2503)
    let f = a.folds(tab).unwrap();
    assert!(f.is_hidden(2504));
    // Two lines added at the top: the regions move without a recomputation.
    key(&mut a, "ctrl+home");
    key(&mut a, "enter");
    key(&mut a, "enter");
    let f = a.folds(tab).unwrap();
    assert!(
        a.folds.get(&tab).unwrap().stale_since.is_some(),
        "recomputation waits"
    );
    assert!(
        f.is_hidden(2506) && !f.is_hidden(2504),
        "{:?}",
        f.regions().last()
    );
    assert!(a.next_deadline().is_some());
    std::thread::sleep(crate::folding::FOLD_DEBOUNCE);
    assert!(
        a.tick(std::time::Instant::now()),
        "the pause asks for a frame"
    );
    a.prepare(Rect::new(0, 0, W, H));
    assert!(a.folds.get(&tab).unwrap().stale_since.is_none());
    assert!(
        a.folds(tab).unwrap().is_hidden(2506),
        "still collapsed after the recomputation"
    );
}

const MD_SRC: &str = "# Guide\n\nRead the [code](src/main.rs) or jump to [usage](#usage).\n\n```rust\nfn main() {}\n```\n\n## Usage\n\n- one\n- two\n";

fn md_app(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    let mut src = MD_SRC.to_string();
    // Long enough to scroll.
    for i in 0..60 {
        src.push_str(&format!("\nParagraph {i}.\n"));
    }
    fs::write(d.join("GUIDE.md"), src).unwrap();
    a.open_path(&d.join("GUIDE.md")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    (a, d)
}

#[test]
fn markdown_preview_beside_follows_and_links() {
    let (mut a, d) = md_app("md-side");
    let (pane, editor_tab, doc) = a.active_editor().unwrap();
    key(&mut a, "alt+v");
    assert_eq!(a.ws.panes().count(), 2, "split beside");
    assert_eq!(
        a.active_editor().map(|e| e.1),
        Some(editor_tab),
        "focus stays in the editor"
    );
    let (ptab, ppane) =
        a.ws.tabs()
            .find(|(_, t)| t.content == TabContent::Preview(doc))
            .map(|(p, t)| (t.id, p))
            .unwrap();
    let s = screen(&mut a);
    assert!(
        s.iter().any(|l| l.contains("◉ GUIDE.md")),
        "preview tab title"
    );
    let body = a.frame.pane(ppane).unwrap().body;
    let in_preview = |s: &[String]| -> Vec<String> {
        (body.y..body.bottom())
            .map(|y| {
                s[y as usize]
                    .chars()
                    .skip(body.x as usize)
                    .take(body.w as usize)
                    .collect::<String>()
                    .trim()
                    .to_string()
            })
            .collect()
    };
    let p = in_preview(&s);
    assert_eq!(p[0], "Guide", "{p:#?}");
    assert!(p[1].starts_with("━━━"));
    assert!(p.iter().any(|l| l == "• one"), "{p:#?}");
    assert!(p.iter().any(|l| l == "fn main() {}"), "{p:#?}");

    // Typing updates it.
    key(&mut a, "ctrl+home");
    key(&mut a, "right");
    key(&mut a, "right");
    typ(&mut a, "Hello ");
    assert_eq!(in_preview(&screen(&mut a))[0], "Hello Guide");

    // Scrolling the editor scrolls the preview to the same block.
    key(&mut a, "pagedown");
    key(&mut a, "pagedown");
    let top = a.views[&editor_tab].scroll_line;
    assert!(top > 10);
    let p = &a.previews[&ptab];
    let r = p.rendered().unwrap();
    assert_eq!(p.scroll, r.row_of_source(top));
    assert!(r.lines[p.scroll].source_line >= top);
    // At the end the preview stops at its own last page.
    key(&mut a, "ctrl+end");
    let p = &a.previews[&ptab];
    let lines = p.rendered().unwrap().lines.len();
    assert_eq!(p.scroll, lines - body.h as usize);

    // Focused preview scrolls on its own with keys and the wheel.
    click(&mut a, body.x + 1, body.y + body.h - 1);
    key(&mut a, "home");
    assert_eq!(a.previews[&ptab].scroll, 0);
    key(&mut a, "down");
    assert_eq!(a.previews[&ptab].scroll, 1);
    mouse(
        &mut a,
        MouseKind::ScrollDown,
        body.x + 2,
        body.y + 2,
        Mods::NONE,
    );
    assert_eq!(a.previews[&ptab].scroll, 1 + a.cfg.scroll_lines);
    key(&mut a, "home");

    // An anchor link scrolls to its heading; a file link opens the file.
    let r = a.previews[&ptab].rendered().unwrap().clone();
    let (row, col) = r
        .lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| l.links.iter().find(|x| x.2 == "#usage").map(|x| (i, x.0)))
        .unwrap();
    click(&mut a, body.x + 1 + col as u16, body.y + row as u16);
    assert_eq!(a.previews[&ptab].scroll, r.anchor("usage").unwrap());
    key(&mut a, "home");
    let (row, col) = r
        .lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| {
            l.links
                .iter()
                .find(|x| x.2 == "src/main.rs")
                .map(|x| (i, x.0))
        })
        .unwrap();
    click(&mut a, body.x + 1 + col as u16, body.y + row as u16);
    let (_, _, opened) = a.active_editor().unwrap();
    assert!(a.docs[&opened].path().unwrap().ends_with("src/main.rs"));

    // Alt+V again closes the preview; closing the last editor closes it too.
    a.ws.focus(pane);
    a.ws.activate(pane, editor_tab);
    key(&mut a, "alt+v");
    assert!(
        a.ws.tabs()
            .all(|(_, t)| t.content != TabContent::Preview(doc))
    );
    key(&mut a, "alt+v");
    assert!(
        a.ws.tabs()
            .any(|(_, t)| t.content == TabContent::Preview(doc))
    );
    a.ws.focus(pane);
    a.ws.activate(pane, editor_tab);
    key(&mut a, "ctrl+s");
    key(&mut a, "ctrl+w");
    assert!(
        a.ws.tabs()
            .all(|(_, t)| t.content != TabContent::Preview(doc)),
        "no orphan preview"
    );
    let _ = d;
}

#[test]
fn markdown_preview_in_place_and_reader_mode() {
    let (mut a, d) = md_app("md-place");
    let (_, editor_tab, doc) = a.active_editor().unwrap();
    key(&mut a, "alt+shift+v");
    let (_, ptab, pdoc) = a.active_preview().expect("preview is the active tab");
    assert_eq!(pdoc, doc);
    assert!(a.active_editor().is_none());
    // Editing keys do nothing to the document while the preview is shown.
    let before = a.docs[&doc].text();
    typ(&mut a, "x");
    assert_eq!(a.docs[&doc].text(), before);
    // Back and forth.
    key(&mut a, "alt+shift+v");
    assert_eq!(a.active_editor().map(|e| e.1), Some(editor_tab));
    key(&mut a, "alt+shift+v");
    assert_eq!(a.active_preview().map(|p| p.1), Some(ptab));
    // Ctrl+W closes just the preview.
    key(&mut a, "ctrl+w");
    assert_eq!(a.active_editor().map(|e| e.1), Some(editor_tab));
    // Not Markdown: a message.
    a.open_path(&d.join("src/main.rs")).unwrap();
    key(&mut a, "alt+v");
    assert!(
        a.status
            .as_ref()
            .unwrap()
            .text
            .contains("Not a Markdown file")
    );
    assert!(!a.read_mode());

    // Reader mode: preview only, full width.
    let (mut r, d) = app("md-read");
    fs::write(d.join("R.md"), MD_SRC).unwrap();
    r.open_path(&d.join("R.md")).unwrap();
    assert!(r.read_mode());
    let s = screen(&mut r);
    assert!(r.frame.left_dock.is_none(), "explorer hidden");
    assert!(
        s.iter()
            .any(|l| l.starts_with("│Guide") || l.contains(" Guide")),
        "{s:#?}"
    );
}

#[test]
fn large_markdown_previews_wait_for_a_pause() {
    let (mut a, d) = app("md-large");
    let body: String = (0..1200).map(|i| format!("line {i}\n\n")).collect();
    fs::write(d.join("BIG.md"), format!("# Big\n\n{body}")).unwrap();
    a.open_path(&d.join("BIG.md")).unwrap();
    key(&mut a, "alt+v");
    let ptab =
        a.ws.tabs()
            .find(|(_, t)| matches!(t.content, TabContent::Preview(_)))
            .unwrap()
            .1
            .id;
    let first = |a: &App| a.previews[&ptab].rendered().unwrap().lines[0].text();
    assert_eq!(first(&a), "Big", "the first rendering is immediate");
    key(&mut a, "ctrl+home");
    key(&mut a, "right");
    key(&mut a, "right");
    typ(&mut a, "So ");
    assert_eq!(first(&a), "Big", "typing does not re-render yet");
    assert!(a.next_deadline().is_some());
    std::thread::sleep(crate::preview::RENDER_DEBOUNCE);
    assert!(a.tick(std::time::Instant::now()));
    a.prepare(Rect::new(0, 0, W, H));
    assert_eq!(first(&a), "So Big");
}

fn tab_ids(a: &App, pane: clycody_layout::PaneId) -> Vec<clycody_layout::TabId> {
    a.ws.pane(pane).unwrap().tabs.iter().map(|t| t.id).collect()
}

#[test]
fn keyboard_moves_tabs_between_groups_and_resizes() {
    use crate::arrange::Border;
    let (mut a, d) = app("arrange-keys");
    a.open_path(&d.join("notes.txt")).unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    let left = a.ws.focused();
    let main_tab = a.ws.active_tab().unwrap().id;
    // No group on the right: a new one is made for the tab.
    key(&mut a, "ctrl+alt+right");
    assert_eq!(a.ws.panes().count(), 2);
    let right = a.ws.focused();
    assert_ne!(right, left);
    assert_eq!(tab_ids(&a, right), vec![main_tab]);
    assert_eq!(tab_ids(&a, left).len(), 1);
    // Its only tab cannot leave to make a group beside itself.
    key(&mut a, "ctrl+alt+right");
    assert!(a.status.as_ref().unwrap().text.contains("only tab"));
    // Back to the left: the emptied group goes away.
    key(&mut a, "ctrl+alt+left");
    assert_eq!(a.ws.panes().count(), 1);
    assert_eq!(a.ws.active_tab().unwrap().id, main_tab);
    // Reordering within the group.
    key(&mut a, "ctrl+shift+pageup");
    assert_eq!(tab_ids(&a, left)[0], main_tab);
    key(&mut a, "ctrl+shift+pagedown");
    assert_eq!(tab_ids(&a, left)[1], main_tab);

    // Resize: the focused group's own border moves the way pressed.
    key(&mut a, "ctrl+alt+right");
    let width = |a: &App, p| a.frame.pane(p).unwrap().rect.w;
    let (lw, rw) = (width(&a, left), width(&a, right_of(&a, left)));
    a.ws.focus(left);
    key(&mut a, "alt+shift+right");
    assert_eq!(width(&a, left), lw + 2, "left grows by two columns");
    assert!(matches!(a.highlighted_border(), Some(Border::Divider(_))));
    let r = right_of(&a, left);
    a.ws.focus(r);
    key(&mut a, "alt+shift+right");
    key(&mut a, "alt+shift+right");
    assert_eq!(
        width(&a, r),
        rw - 6,
        "from the right group its left border moves right"
    );
    a.run(clycody_layout::Action::LayoutEqualize);
    a.prepare(Rect::new(0, 0, W, H));
    assert_eq!(width(&a, left), lw);
    // No horizontal border: up/down move the bottom dock when it is open.
    key(&mut a, "alt+shift+up");
    assert!(a.status.as_ref().unwrap().text.contains("No border"));
    key(&mut a, "ctrl+j");
    let h = a.ws.bottom.size;
    key(&mut a, "alt+shift+up");
    assert_eq!(a.ws.bottom.size, h + 1);
    assert_eq!(
        a.highlighted_border(),
        Some(Border::Dock(clycody_layout::DockSide::Bottom))
    );
    // From the explorer, left/right size it.
    a.focus = Focus::Explorer;
    let w = a.ws.left.size;
    key(&mut a, "alt+shift+right");
    assert_eq!(a.ws.left.size, w + 2);
    key(&mut a, "alt+shift+left");
    assert_eq!(a.ws.left.size, w);
    // The highlight fades.
    a.border_flash = a
        .border_flash
        .map(|(b, at)| (b, at - crate::arrange::HIGHLIGHT_TTL));
    assert!(a.tick(std::time::Instant::now()));
    assert_eq!(a.highlighted_border(), None);
}

fn right_of(a: &App, left: clycody_layout::PaneId) -> clycody_layout::PaneId {
    a.ws.panes().map(|p| p.id).find(|p| *p != left).unwrap()
}

#[test]
fn mouse_drags_tabs_between_groups() {
    let (mut a, d) = app("arrange-mouse");
    a.open_path(&d.join("notes.txt")).unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    let first = a.ws.focused();
    let main_tab = a.ws.active_tab().unwrap().id;
    let slot = |a: &App, p, t| {
        a.frame
            .pane(p)
            .unwrap()
            .tabs
            .iter()
            .find(|s| s.tab == t)
            .unwrap()
            .rect
    };
    let body = a.frame.pane(first).unwrap().body;

    // A click without moving only activates the tab.
    let r = slot(&a, first, main_tab);
    click(&mut a, r.x + 1, r.y);
    assert_eq!(a.ws.panes().count(), 1);

    // Drag to the right edge of the editor: a new group on the right.
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        r.x + 1,
        r.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        body.right() - 2,
        body.y + body.h / 2,
        Mods::NONE,
    );
    let drag = a.tab_drag.unwrap();
    assert!(drag.active);
    let zone = drag.drop.unwrap().1;
    assert_eq!(zone.right(), body.right(), "right half highlighted");
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| view::render(f, &a)).unwrap();
    let buf = t.backend().buffer().clone();
    assert_eq!(buf[(zone.x + 1, zone.y + 1)].bg, crate::theme::drop_zone());
    assert_eq!(
        buf[(body.x + 1, body.y + 1)].bg,
        crate::theme::text()
            .bg
            .unwrap_or(ratatui::style::Color::Reset)
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        body.right() - 2,
        body.y + body.h / 2,
        Mods::NONE,
    );
    assert_eq!(a.ws.panes().count(), 2);
    let second = right_of(&a, first);
    assert_eq!(tab_ids(&a, second), vec![main_tab]);

    // Drag it into the first group's tab strip, before its tab.
    let notes = tab_ids(&a, first)[0];
    let r = slot(&a, second, main_tab);
    let target = slot(&a, first, notes);
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        r.x + 1,
        r.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        target.x + 1,
        target.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        target.x + 1,
        target.y,
        Mods::NONE,
    );
    assert_eq!(a.ws.panes().count(), 1, "the emptied group closes");
    assert_eq!(tab_ids(&a, first), vec![main_tab, notes]);

    // Reorder within the strip: drag the first tab past the second.
    let r = slot(&a, first, main_tab);
    let end = slot(&a, first, notes);
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        r.x + 1,
        r.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        end.right() + 2,
        end.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        end.right() + 2,
        end.y,
        Mods::NONE,
    );
    assert_eq!(tab_ids(&a, first), vec![notes, main_tab]);

    // Esc cancels; the middle of its own group is not a target.
    let r = slot(&a, first, main_tab);
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        r.x + 1,
        r.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        body.x + body.w / 2,
        body.y + body.h / 2,
        Mods::NONE,
    );
    assert!(a.tab_drag.unwrap().drop.is_none());
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        body.x + 1,
        body.y + body.h / 2,
        Mods::NONE,
    );
    assert!(a.tab_drag.unwrap().drop.is_some());
    key(&mut a, "esc");
    assert!(a.tab_drag.is_none());
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        body.x + 1,
        body.y + body.h / 2,
        Mods::NONE,
    );
    assert_eq!(a.ws.panes().count(), 1);

    // Dragging a divider highlights it.
    key(&mut a, "ctrl+alt+down");
    let div = a.frame.dividers[0];
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        div.rect.x + 3,
        div.rect.y,
        Mods::NONE,
    );
    assert_eq!(
        a.highlighted_border(),
        Some(crate::arrange::Border::Divider(div.node))
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        div.rect.x + 3,
        div.rect.y + 3,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        div.rect.x + 3,
        div.rect.y + 3,
        Mods::NONE,
    );
    assert!(a.frame.dividers[0].rect.y > div.rect.y, "moved down");
    assert_eq!(a.highlighted_border(), None);
}

#[test]
fn markdown_preview_text_selection() {
    let (mut a, d) = app("md-select");
    fs::write(
        d.join("S.md"),
        "# Title\n\nFirst line of text with a [link](#title).\n\nSecond paragraph here.\n",
    )
    .unwrap();
    a.open_path(&d.join("S.md")).unwrap();
    assert!(a.read_mode());
    a.prepare(Rect::new(0, 0, W, H));
    let (pane, ptab, _) = a.active_preview().unwrap();
    let body = a.frame.pane(pane).unwrap().body;
    let x0 = body.x + 1;
    let rows = |a: &App| {
        a.previews[&ptab]
            .rendered()
            .unwrap()
            .lines
            .iter()
            .map(|l| l.text())
            .collect::<Vec<_>>()
    };
    let r = rows(&a);
    let first = r.iter().position(|l| l.starts_with("First")).unwrap() as u16;
    let second = r.iter().position(|l| l.starts_with("Second")).unwrap() as u16;

    // Drag from "line" to "Second" (exclusive end cell 6).
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        x0 + 6,
        body.y + first,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        x0 + 6,
        body.y + second,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        x0 + 6,
        body.y + second,
        Mods::NONE,
    );
    assert_eq!(
        a.preview_selection(ptab).as_deref(),
        Some("line of text with a link.\n\nSecond")
    );
    // Drawn highlighted.
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| view::render(f, &a)).unwrap();
    let buf = t.backend().buffer().clone();
    let sel_bg = crate::theme::selection().bg;
    assert_eq!(buf[(x0 + 7, body.y + first)].bg, sel_bg.unwrap());
    assert_ne!(Some(buf[(x0 + 2, body.y + first)].bg), sel_bg);
    // Ctrl+C copies via OSC 52 and the internal clipboard.
    a.outbox.clear();
    key(&mut a, "ctrl+c");
    assert_eq!(a.clipboard, "line of text with a link.\n\nSecond");
    assert!(!a.outbox.is_empty());
    assert!(a.status.as_ref().unwrap().text.contains("Copied 3 lines"));

    // Double-click selects a word, triple-click a line.
    click(&mut a, x0 + 2, body.y + second);
    click(&mut a, x0 + 2, body.y + second);
    assert_eq!(a.preview_selection(ptab).as_deref(), Some("Second"));
    click(&mut a, x0 + 2, body.y + second);
    assert_eq!(
        a.preview_selection(ptab).as_deref(),
        Some("Second paragraph here.")
    );

    // A click without moving still follows a link and clears the selection.
    a.last_click_reset();
    let (lrow, lcol) = {
        let r = a.previews[&ptab].rendered().unwrap();
        r.lines
            .iter()
            .enumerate()
            .find_map(|(i, l)| l.links.first().map(|x| (i, x.0)))
            .unwrap()
    };
    key(&mut a, "down");
    let scroll = a.previews[&ptab].scroll;
    click(&mut a, x0 + lcol as u16, body.y + (lrow - scroll) as u16);
    assert_eq!(a.previews[&ptab].scroll, 0, "#title link scrolled up");
    assert!(a.preview_selection(ptab).is_none());

    // Ctrl+A selects everything; Esc clears.
    key(&mut a, "ctrl+a");
    assert!(a.preview_selection(ptab).unwrap().starts_with("Title"));
    key(&mut a, "esc");
    assert!(a.preview_selection(ptab).is_none());
    key(&mut a, "ctrl+c");
    assert!(a.status.as_ref().unwrap().text.contains("Select text"));
}

fn settings_app(tag: &str) -> (App, PathBuf, PathBuf) {
    let (mut a, d) = app(tag);
    let user = d.join("user-config.toml");
    fs::write(&user, "# mine\n[editor]\ntab_size = 4 # keep\n").unwrap();
    let src = clycody_config::ConfigSources::new(Some(user.clone()), &d, &[]).unwrap();
    a.configure(src.load());
    a.set_config_sources(src);
    a.prepare(Rect::new(0, 0, W, H));
    (a, d, user)
}

fn selected_title(a: &App) -> String {
    let rows = a.settings_rows();
    let st = a.settings_ui.as_ref().unwrap();
    a.settings_row_views(&rows)[st.selected].title.clone()
}

#[test]
fn settings_window_search_change_and_reset() {
    let (mut a, d, user) = settings_app("settings");
    key(&mut a, "f10");
    assert!(a.settings_ui.is_some());
    let s = screen(&mut a);
    assert!(s.iter().any(|l| l.contains("Settings")), "{s:#?}");
    assert!(s.iter().any(|l| l.contains("Search settings")));
    assert!(s.iter().any(|l| l.contains("Tab Size")));
    assert_eq!(
        selected_title(&a),
        "Color Theme",
        "first row selected, header skipped"
    );

    // Type to search; Left/Right adjust a number and save it at once.
    typ(&mut a, "tab size");
    assert_eq!(selected_title(&a), "Tab Size");
    key(&mut a, "right");
    key(&mut a, "right");
    assert_eq!(a.cfg.tab_width, 6, "applied immediately");
    let text = fs::read_to_string(&user).unwrap();
    assert!(
        text.starts_with("# mine\n[editor]\ntab_size = 6 # keep"),
        "{text}"
    );
    assert!(a.status.as_ref().unwrap().text.contains("Tab Size = 6"));
    assert!(
        screen(&mut a).iter().any(|l| l.contains("● Tab Size")),
        "modified dot"
    );

    // Enter on a number edits it as text; a bad value is explained, not saved.
    key(&mut a, "enter");
    key(&mut a, "backspace");
    typ(&mut a, "99");
    key(&mut a, "enter");
    let err = a.settings_ui.as_ref().unwrap().error.clone().unwrap();
    assert!(err.contains("from 1 to 16"), "{err}");
    assert!(fs::read_to_string(&user).unwrap().contains("tab_size = 6"));
    key(&mut a, "esc");
    assert!(a.settings_ui.as_ref().unwrap().edit.is_none());
    assert_eq!(
        a.settings_ui.as_ref().unwrap().query,
        "tab size",
        "Esc only left the edit"
    );

    // Del resets to the default (the key leaves the file).
    key(&mut a, "delete");
    assert_eq!(a.cfg.tab_width, 4);
    assert!(!fs::read_to_string(&user).unwrap().contains("tab_size"));

    // Esc clears the search, Space toggles a switch.
    key(&mut a, "esc");
    assert!(a.settings_ui.as_ref().unwrap().query.is_empty());
    typ(&mut a, "spaces");
    assert_eq!(selected_title(&a), "Insert Spaces");
    key(&mut a, "enter");
    assert!(!a.settings().editor.insert_spaces);

    // A choice cycles.
    for _ in 0..6 {
        key(&mut a, "backspace");
    }
    typ(&mut a, "folding");
    key(&mut a, "right");
    assert_eq!(
        a.settings().editor.fold_mode,
        clycody_config::FoldMode::Indent
    );

    // Modified section lists only what the file sets.
    key(&mut a, "esc");
    key(&mut a, "tab");
    let rows = a.settings_rows();
    let titles: Vec<String> = a
        .settings_row_views(&rows)
        .into_iter()
        .filter(|v| !v.header)
        .map(|v| v.title)
        .collect();
    assert_eq!(titles, vec!["Insert Spaces", "Folding"]);

    // Workspace layer: commands are locked, other values go to .clycody/config.toml.
    key(&mut a, "shift+tab");
    key(&mut a, "f2");
    assert_eq!(
        a.settings_ui.as_ref().unwrap().layer,
        clycody_config::Layer::Project
    );
    typ(&mut a, "rust server command");
    assert_eq!(selected_title(&a), "Rust: Server Command");
    key(&mut a, "enter");
    assert!(
        a.settings_ui
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("user settings")
    );
    assert!(a.settings_ui.as_ref().unwrap().edit.is_none());
    key(&mut a, "esc"); // the message
    key(&mut a, "esc"); // the search
    typ(&mut a, "scroll margin");
    key(&mut a, "right");
    let ws = fs::read_to_string(d.join(".clycody/config.toml")).unwrap();
    assert!(ws.contains("scroll_off = "), "{ws}");

    // Esc with an empty search closes.
    key(&mut a, "esc");
    key(&mut a, "esc");
    assert!(a.settings_ui.is_none());
    // The watcher's later reload of the same files is silent.
    let before = a.status.clone();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    assert_eq!(a.status, before);
}

#[test]
fn settings_window_shortcuts_and_mouse() {
    let (mut a, _d, user) = settings_app("settings-keys");
    a.run(Action::SettingsShortcuts);
    let st = a.settings_ui.as_ref().unwrap();
    assert_eq!(crate::settings_ui::SECTIONS[st.section], "Shortcuts");
    typ(&mut a, "save all");
    assert_eq!(selected_title(&a), "File: Save All");
    // Enter, then the new keys.
    key(&mut a, "enter");
    assert!(a.settings_ui.as_ref().unwrap().capture);
    key(&mut a, "x"); // a plain letter is refused
    assert!(a.settings_ui.as_ref().unwrap().error.is_some());
    key(&mut a, "ctrl+alt+s");
    assert!(!a.settings_ui.as_ref().unwrap().capture);
    assert_eq!(
        a.keymap.resolve(
            &[clycody_layout::Scope::Global],
            clycody_layout::Chord::parse("ctrl+alt+s").unwrap()
        ),
        Some(Action::FileSaveAll)
    );
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains("action = \"file.save_all\"")
    );
    let rows = a.settings_rows();
    let v = &a.settings_row_views(&rows)[a.settings_ui.as_ref().unwrap().selected];
    assert!(v.value.contains("Ctrl+Alt+S") && v.modified, "{v:?}");
    // Del restores the default; Backspace in capture removes every shortcut.
    key(&mut a, "delete");
    assert!(!fs::read_to_string(&user).unwrap().contains("keymap"));
    key(&mut a, "esc");
    typ(&mut a, "file: save");
    assert_eq!(selected_title(&a), "File: Save");
    key(&mut a, "enter");
    key(&mut a, "backspace");
    assert!(a.keymap.chords_for(Action::FileSave).is_empty());
    key(&mut a, "delete");
    assert!(!a.keymap.chords_for(Action::FileSave).is_empty());

    // Mouse: sections, rows, values, outside closes.
    key(&mut a, "esc");
    let l = crate::settings_ui::layout(a.frame.area);
    click(&mut a, l.sections.x + 1, l.sections.y + 3); // Editor
    assert_eq!(a.settings_ui.as_ref().unwrap().section, 3);
    let rows = a.settings_rows();
    let i = rows
        .iter()
        .position(
            |r| matches!(r, crate::settings_ui::Row::Setting(s) if s.key == "editor.auto_complete"),
        )
        .unwrap();
    let y = l.list.y + (i - a.settings_ui.as_ref().unwrap().scroll) as u16;
    let before = a.settings().editor.auto_complete;
    click(&mut a, l.value_x + 1, y);
    assert_eq!(
        a.settings().editor.auto_complete,
        !before,
        "clicking the value toggles it"
    );
    assert_eq!(selected_title(&a), "Suggestions While Typing");
    click(&mut a, l.tabs[1].x + 1, l.tabs[1].y);
    assert_eq!(
        a.settings_ui.as_ref().unwrap().layer,
        clycody_config::Layer::Project
    );
    mouse(
        &mut a,
        MouseKind::ScrollDown,
        l.list.x + 2,
        l.list.y + 1,
        Mods::NONE,
    );
    click(&mut a, 0, 0);
    assert!(a.settings_ui.is_none());
    // The TOML file is one command away.
    a.run(Action::SettingsUserFile);
    let (_, _, doc) = a.active_editor().unwrap();
    assert_eq!(a.docs[&doc].path().unwrap(), user.as_path());
}

fn term_inputs(a: &mut App) -> Vec<Vec<u8>> {
    std::mem::take(&mut a.term_out)
        .into_iter()
        .filter_map(|r| match r {
            crate::sessions::TermRequest::Input { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect()
}

fn status_rect(a: &App, item: crate::sessions::StatusItem) -> Rect {
    a.status_item_rects()
        .into_iter()
        .find(|(i, _, _)| *i == item)
        .unwrap()
        .1
}

#[test]
fn terminal_panel_from_the_status_bar_and_keys() {
    use crate::sessions::{StatusItem, TermRequest};
    use clycody_term::{TermEvent, TermId};
    let (mut a, d) = app("term");
    a.prepare(Rect::new(0, 0, W, H));
    let s = screen(&mut a);
    assert!(
        s[H as usize - 1].contains("⌨ Terminal") && s[H as usize - 1].contains("✦ Agents"),
        "{}",
        s[H as usize - 1]
    );

    // Clicking the status button opens the panel with a shell in the workspace.
    let t = status_rect(&a, StatusItem::Terminal);
    click(&mut a, t.x + 1, t.y);
    assert!(a.ws.bottom.open && a.terminal_has_keys());
    let spawn = a.term_out.iter().find_map(|r| match r {
        TermRequest::Spawn { id, spec } => Some((*id, spec.clone())),
        _ => None,
    });
    let (id, spec) = spawn.expect("a shell is started");
    assert_eq!(spec.command, None, "the user's shell");
    assert_eq!(spec.cwd, d);
    a.prepare(Rect::new(0, 0, W, H));
    let area = a.terms.area;
    // The shell gets the panel's size, at start or by a resize right after.
    let sized = (spec.rows, spec.cols) == (area.h, area.w)
        || a.term_out.iter().any(|r| matches!(r, TermRequest::Resize { rows, cols, .. } if (*rows, *cols) == (area.h, area.w)));
    assert!(sized, "{:?} vs {area:?}", a.term_out);
    assert_eq!(a.shown_session().unwrap().emu.size(), (area.h, area.w));
    a.term_out.clear();

    // Output shows in the panel, with colours; the cursor sits after the prompt.
    a.term_event(TermEvent::Output {
        id,
        bytes: b"hello \x1b[32mworld\x1b[0m\r\n$ ".to_vec(),
    });
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| view::render(f, &a)).unwrap();
    let buf = t.backend().buffer().clone();
    let row: String = (area.x..area.x + 11)
        .map(|x| buf[(x, area.y)].symbol().to_string())
        .collect();
    assert_eq!(row, "hello world");
    assert_eq!(
        buf[(area.x + 6, area.y)].fg,
        ratatui::style::Color::Indexed(2)
    );
    assert_eq!(view::cursor_position(&a), Some((area.x + 2, area.y + 1)));
    let s = screen(&mut a);
    assert!(s[(area.y - 1) as usize].contains("TERMINAL"));

    // Keys go to the shell, including the ones the editor would take.
    typ(&mut a, "ls");
    key(&mut a, "enter");
    key(&mut a, "ctrl+c");
    key(&mut a, "ctrl+s");
    key(&mut a, "up");
    assert_eq!(
        term_inputs(&mut a),
        vec![
            b"l".to_vec(),
            b"s".to_vec(),
            b"\r".to_vec(),
            vec![3],
            vec![19],
            b"\x1b[A".to_vec()
        ]
    );
    // Programs' queries are answered.
    a.term_event(TermEvent::Output {
        id,
        bytes: b"\x1b[6n".to_vec(),
    });
    assert_eq!(term_inputs(&mut a), vec![b"\x1b[2;3R".to_vec()]);
    // Pastes are bracketed when the shell asks.
    a.term_event(TermEvent::Output {
        id,
        bytes: b"\x1b[?2004h".to_vec(),
    });
    a.handle(InputEvent::Paste("echo hi\n".into()));
    assert_eq!(
        term_inputs(&mut a),
        vec![b"\x1b[200~echo hi\r\x1b[201~".to_vec()]
    );

    // Select with the mouse; Ctrl+C then copies instead of interrupting.
    mouse(
        &mut a,
        MouseKind::Down(Button::Left),
        area.x,
        area.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Drag(Button::Left),
        area.x + 4,
        area.y,
        Mods::NONE,
    );
    mouse(
        &mut a,
        MouseKind::Up(Button::Left),
        area.x + 4,
        area.y,
        Mods::NONE,
    );
    key(&mut a, "ctrl+c");
    assert_eq!(a.clipboard, "hello");
    assert!(term_inputs(&mut a).is_empty());

    // The wheel scrolls the history.
    for i in 0..40 {
        a.term_event(TermEvent::Output {
            id,
            bytes: format!("line {i}\r\n").into_bytes(),
        });
    }
    mouse(
        &mut a,
        MouseKind::ScrollUp,
        area.x + 1,
        area.y + 1,
        Mods::NONE,
    );
    assert_eq!(a.shown_session().unwrap().emu.scrollback(), 3);
    assert!(screen(&mut a).iter().any(|l| l.contains("lines back")));
    typ(&mut a, "x");
    assert_eq!(
        a.shown_session().unwrap().emu.scrollback(),
        0,
        "typing returns to the live screen"
    );
    a.term_out.clear();

    // A second terminal; chips switch and close them.
    key(&mut a, "alt+shift+t");
    a.prepare(Rect::new(0, 0, W, H));
    let second = a.terms.shell.unwrap();
    assert_ne!(second, id);
    let chip =
        |a: &App, c: crate::sessions::Chip| a.terms.chips.iter().find(|(x, _)| *x == c).unwrap().1;
    let first_chip = chip(&a, crate::sessions::Chip::Session(id));
    click(&mut a, first_chip.x + 1, first_chip.y);
    assert_eq!(a.terms.shell, Some(id));
    let close = chip(&a, crate::sessions::Chip::Close(second));
    click(&mut a, close.x, close.y);
    assert!(a.term_out.contains(&TermRequest::Kill { id: second }));
    assert_eq!(a.terms.sessions.len(), 1);

    // Kept shortcuts: Alt+T hides the panel, and again shows the same shell.
    key(&mut a, "alt+t");
    assert!(!a.ws.bottom.open);
    assert_eq!(a.focus, Focus::Editor);
    key(&mut a, "alt+t");
    assert!(a.terminal_has_keys());
    assert_eq!(a.terms.sessions.len(), 1, "no new shell");
    // Clicking the active status button hides it.
    a.prepare(Rect::new(0, 0, W, H));
    let t = status_rect(&a, StatusItem::Terminal);
    click(&mut a, t.x + 1, t.y);
    assert!(!a.ws.bottom.open);

    // A shell that exits says so; Enter closes it and the panel.
    key(&mut a, "alt+t");
    a.term_event(TermEvent::Exited {
        id,
        code: Some(1),
        error: None,
    });
    assert!(
        screen(&mut a)
            .iter()
            .any(|l| l.contains("Process exited with code 1"))
    );
    a.term_out.clear();
    typ(&mut a, "x");
    assert!(
        term_inputs(&mut a).is_empty(),
        "nothing is sent to a finished process"
    );
    key(&mut a, "enter");
    assert!(a.terms.sessions.is_empty());
    assert!(!a.ws.bottom.open);
    let _ = TermId(0);
}

#[test]
fn agents_panel_launches_agent_clis() {
    use crate::sessions::{StatusItem, TermRequest, agent_entries};
    let (mut a, _d) = app("agents");
    a.prepare(Rect::new(0, 0, W, H));
    let b = status_rect(&a, StatusItem::Agents);
    click(&mut a, b.x + 1, b.y);
    assert!(a.terminal_has_keys());
    assert!(
        a.term_out.is_empty(),
        "the launcher starts nothing by itself"
    );
    let s = screen(&mut a);
    assert!(s.iter().any(|l| l.contains("Start an agent")), "{s:#?}");
    assert!(s.iter().any(|l| l.contains("Claude Code")));
    assert!(s.iter().any(|l| l.contains("Codex")));
    let entries = agent_entries();
    // A missing agent explains itself.
    if let Some(i) = entries.iter().position(|e| !e.installed) {
        a.terms.launcher = i;
        key(&mut a, "enter");
        assert!(a.status.as_ref().unwrap().text.contains("not installed"));
        assert!(a.term_out.is_empty());
    }
    // An installed one runs in the panel (clicking its row).
    if let Some(i) = entries.iter().position(|e| e.installed) {
        a.prepare(Rect::new(0, 0, W, H));
        let row = a.terms.launcher_rows[i];
        click(&mut a, row.x + 3, row.y);
        let cmd = a.term_out.iter().find_map(|r| match r {
            TermRequest::Spawn { spec, .. } => spec.command.clone(),
            _ => None,
        });
        assert_eq!(cmd.as_deref(), Some(entries[i].command.as_str()));
        assert!(a.shown_session().is_some());
        let s = screen(&mut a);
        assert!(s[H as usize - 1].contains("✦ Agents 1"));
        // "+ agent" goes back to the launcher; the agent keeps running.
        a.prepare(Rect::new(0, 0, W, H));
        let plus = a
            .terms
            .chips
            .iter()
            .find(|(c, _)| *c == crate::sessions::Chip::New)
            .unwrap()
            .1;
        click(&mut a, plus.x + 1, plus.y);
        assert!(a.shown_session().is_none());
        assert_eq!(a.terms.sessions.len(), 1);
    }
    // The keyboard: Up/Down pick, Esc leaves.
    key(&mut a, "down");
    key(&mut a, "esc");
    assert_eq!(a.focus, Focus::Editor);
    // Alt+A toggles.
    key(&mut a, "alt+a");
    assert!(a.terminal_has_keys());
    key(&mut a, "alt+a");
    assert!(!a.ws.bottom.open);
}

fn themed_app(tag: &str) -> (App, PathBuf, PathBuf) {
    let (mut a, d) = app(tag);
    let user = d.join("cfg/config.toml");
    fs::create_dir_all(d.join("cfg/themes")).unwrap();
    fs::write(&user, "# mine\n").unwrap();
    let src = clycody_config::ConfigSources::new(Some(user.clone()), &d, &[]).unwrap();
    a.configure(src.load());
    a.set_config_sources(src);
    a.env_truecolor = true;
    a.prepare(Rect::new(0, 0, W, H));
    (a, d, user)
}

fn rendered(a: &mut App) -> ratatui::buffer::Buffer {
    a.prepare(Rect::new(0, 0, W, H));
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| view::render(f, a)).unwrap();
    t.backend().buffer().clone()
}

#[test]
fn themes_switch_from_settings_and_colour_everything() {
    use ratatui::style::Color;
    let (mut a, d, user) = themed_app("themes");
    a.open_path(&d.join("src/main.rs")).unwrap();
    // The default keeps the terminal's background.
    let body = a.frame.panes[0].body;
    assert_eq!(rendered(&mut a)[(body.x + 30, body.y + 5)].bg, Color::Reset);
    assert!(a.theme_list().len() >= 17);

    // Settings: "color theme", Right previews and saves the next theme.
    a.run(Action::ThemeSelect);
    assert_eq!(selected_title(&a), "Color Theme");
    let s = screen(&mut a);
    assert!(s.iter().any(|l| l.contains("‹ Dark ›")), "{s:#?}");
    let next = a.next_theme(1);
    key(&mut a, "right");
    assert_eq!(a.settings().appearance.theme, next);
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains(&format!("theme = \"{next}\""))
    );
    // Straight to Dracula through the file, as a user would share it.
    key(&mut a, "esc");
    key(&mut a, "esc");
    fs::write(&user, "[appearance]\ntheme = \"dracula\"\n").unwrap();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    assert_eq!(a.applied_theme.as_ref().unwrap().id, "dracula");
    let buf = rendered(&mut a);
    let bg = Color::Rgb(0x28, 0x2a, 0x36);
    assert_eq!(buf[(body.x + 30, body.y + 5)].bg, bg, "editor background");
    assert_eq!(
        buf[(0, H - 1)].bg,
        Color::Rgb(0x19, 0x1a, 0x21),
        "status bar"
    );
    // `fn` is a keyword: Dracula pink.
    let row: String = (body.x..body.right())
        .map(|x| buf[(x, body.y)].symbol().to_string())
        .collect();
    let fn_x = body.x + row[..row.find("fn").unwrap()].chars().count() as u16;
    assert_eq!(buf[(fn_x, body.y)].fg, Color::Rgb(0xff, 0x79, 0xc6));

    // Without true colour the same theme uses the nearest 256 colours.
    a.env_truecolor = false;
    a.applied_theme = None;
    a.apply_theme();
    let buf = rendered(&mut a);
    assert_eq!(
        buf[(body.x + 30, body.y + 5)].bg,
        Color::Indexed(clycody_theme::rgb_to_256(0x28, 0x2a, 0x36))
    );

    // An unknown theme falls back to dark and says so.
    fs::write(&user, "[appearance]\ntheme = \"nope\"\n").unwrap();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    assert!(
        a.status
            .as_ref()
            .unwrap()
            .text
            .contains("unknown theme nope")
    );
    assert_eq!(a.applied_theme.as_ref().unwrap().id, "dark");
}

#[test]
fn user_themes_load_reload_and_start_from_the_current_one() {
    use ratatui::style::Color;
    let (mut a, d, user) = themed_app("user-themes");
    let dir = d.join("cfg/themes");
    fs::write(
        dir.join("sunset.json"),
        r##"{ "name": "Sunset", "extends": "dracula", "palette": { "background": "#301010" } }"##,
    )
    .unwrap();
    a.run(Action::ThemesReload);
    assert!(
        a.theme_list()
            .iter()
            .any(|t| t.id == "sunset" && !t.builtin)
    );
    fs::write(&user, "[appearance]\ntheme = \"sunset\"\n").unwrap();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    let at = (40, 3);
    assert_eq!(
        rendered(&mut a)[at].bg,
        Color::Rgb(0x30, 0x10, 0x10),
        "parent styles, child palette"
    );

    // Saving the file shows the change without restarting.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(
        dir.join("sunset.json"),
        r##"{ "name": "Sunset", "extends": "dracula", "palette": { "background": "#103010" }, "styles": { "bogus.token": "red" } }"##,
    )
    .unwrap();
    a.theme_checked -= std::time::Duration::from_secs(2);
    assert!(a.tick(std::time::Instant::now()));
    rendered(&mut a);
    assert_eq!(rendered(&mut a)[at].bg, Color::Rgb(0x10, 0x30, 0x10));
    assert!(
        a.status.as_ref().unwrap().text.contains("bogus.token"),
        "warnings are shown"
    );

    // A Markdown preview is re-rendered in the new colours.
    fs::write(d.join("T.md"), "# Title\n").unwrap();
    a.open_path(&d.join("T.md")).unwrap();
    key(&mut a, "alt+shift+v");
    let (_, ptab, _) = a.active_preview().unwrap();
    rendered(&mut a);
    let h1 = |a: &App| a.previews[&ptab].rendered().unwrap().lines[0].spans[0].1.fg;
    assert_eq!(h1(&a), Some(Color::Rgb(0xbd, 0x93, 0xf9)), "dracula purple");
    fs::write(&user, "[appearance]\ntheme = \"light\"\n").unwrap();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    rendered(&mut a);
    assert_eq!(h1(&a), Some(Color::Rgb(0x09, 0x69, 0xda)), "light blue");

    // New theme from the current one: a file that extends it, selected and opened.
    a.run(Action::ThemeNew);
    let file = dir.join("my-theme.json");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"extends\": \"light\""), "{text}");
    assert_eq!(a.settings().appearance.theme, "my-theme");
    assert_eq!(a.applied_theme.as_ref().unwrap().id, "my-theme");
    let (_, _, doc) = a.active_editor().unwrap();
    assert_eq!(a.docs[&doc].path().unwrap(), file.as_path());
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains("theme = \"my-theme\"")
    );
}

#[test]
fn terminal_colours_follow_the_theme() {
    use clycody_term::TermEvent;
    use ratatui::style::Color;
    let (mut a, _d, user) = themed_app("term-theme");
    fs::write(&user, "[appearance]\ntheme = \"dracula\"\n").unwrap();
    let loaded = a.config_sources.as_ref().unwrap().load();
    a.reload_config(loaded);
    key(&mut a, "alt+t");
    rendered(&mut a);
    let id = a.terms.shell.unwrap();
    a.term_event(TermEvent::Output {
        id,
        bytes: b"\x1b[31mred\x1b[38;5;200mpink".to_vec(),
    });
    let area = a.terms.area;
    let buf = rendered(&mut a);
    assert_eq!(
        buf[(area.x, area.y)].fg,
        Color::Rgb(0xff, 0x55, 0x55),
        "ANSI red from the theme"
    );
    assert_eq!(
        buf[(area.x + 3, area.y)].fg,
        Color::Indexed(200),
        "the 256-colour cube is unchanged"
    );
}

#[test]
fn file_icons_follow_the_setting_and_the_theme() {
    let (mut a, d, user) = themed_app("icons");
    a.open_path(&d.join("src/main.rs")).unwrap();
    let set = |a: &mut App, icons: &str| {
        fs::write(
            &user,
            format!("[appearance]\ntheme = \"mine\"\nicons = \"{icons}\"\n"),
        )
        .unwrap();
        let loaded = a.config_sources.as_ref().unwrap().load();
        a.reload_config(loaded);
        screen(a)
    };
    let has = |s: &[String], t: &str| s.iter().any(|l| l.contains(t));
    let theme = |rs: &str| {
        let json = format!(
            r##"{{ "name": "Mine", "icons": {{ "extensions": {{ "rs": {rs} }},
                "names": {{ "notes.txt": "N" }} }} }}"##
        );
        fs::write(d.join("cfg/themes/mine.json"), json).unwrap();
    };
    theme(r##"{ "fg": "#ff0000" }"##);
    a.reload_themes();

    // `auto` follows what the terminal ships.
    let s = set(&mut a, "auto");
    assert!(
        has(&s, "▾ src") && has(&s, "◆ main.rs") && has(&s, "N notes.txt"),
        "{s:?}"
    );
    assert!(s[0].contains(" ◆ main.rs × "), "{}", s[0]);
    a.env_nerd_font = true;
    a.apply_theme();
    assert!(has(&screen(&mut a), "\u{e7a8} main.rs"));
    a.env_nerd_font = false;
    let s = set(&mut a, "nerd");
    assert!(
        has(&s, "▾ \u{f07c} src") && has(&s, "\u{e7a8} main.rs"),
        "{s:?}"
    );

    // Coloured in the tab and in the palette; the selected row stays plain.
    let red = ratatui::style::Color::Rgb(255, 0, 0);
    let tab = a.frame.panes[0].tabs[0].rect;
    assert_eq!(rendered(&mut a)[(tab.x + 1, tab.y)].fg, red);
    a.set_files(vec!["notes.txt".into(), "src/main.rs".into()]);
    key(&mut a, "ctrl+p");
    typ(&mut a, "s");
    let buf = rendered(&mut a);
    let p = a.palette.as_ref().unwrap();
    let row = p
        .items
        .iter()
        .position(|i| i.label == "src/main.rs")
        .unwrap();
    let cell = &buf[(p.rect.x + 2, p.rect.y + 2 + row as u16)];
    assert_eq!(cell.symbol(), "\u{e7a8}");
    assert_eq!(cell.fg == red, row != p.palette.selected);
    key(&mut a, "esc");

    // A wide icon widens the column for all, so names stay aligned.
    theme(r#""🦀""#);
    a.reload_themes();
    let buf = rendered(&mut a);
    let col = |name: &str| {
        (1..H).find_map(|y| {
            let line: Vec<&str> = (0..27).map(|x| buf[(x, y)].symbol()).collect();
            (0..27).find(|&x| line[x..].concat().starts_with(name))
        })
    };
    assert_eq!(col("main.rs").unwrap(), col("notes.txt").unwrap() + 2);

    let s = set(&mut a, "off");
    assert!(has(&s, "▾ src") && s[0].contains(" main.rs × "), "{s:?}");
    assert!(!has(&s, "🦀") && !has(&s, "N notes.txt"));
}
