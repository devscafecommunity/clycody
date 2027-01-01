//! End-to-end tests of terminal and agent tabs.

use std::fs;

use clycody_layout::{Action, Mods, Rect, TabContent};
use clycody_term::{TermEvent, TermId};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::app::{App, Focus};
use crate::app_tests::{H, W, active_text, app, click, key, mouse, screen, status, typ};
use crate::input::{Button, InputEvent, MouseInput, MouseKind};
use crate::sessions::{StatusItem, TermRequest, TermSession, agent_entries, launcher_row};
use crate::view;

const LEFT: Button = Button::Left;

fn term_inputs(a: &mut App) -> Vec<Vec<u8>> {
    std::mem::take(&mut a.term_out)
        .into_iter()
        .filter_map(|r| match r {
            TermRequest::Input { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect()
}

fn status_rect(a: &App, item: StatusItem) -> Rect {
    let items = a.status_item_rects();
    items.into_iter().find(|(i, _, _)| *i == item).unwrap().1
}

fn output(a: &mut App, id: TermId, bytes: &[u8]) {
    let bytes = bytes.to_vec();
    a.term_event(TermEvent::Output { id, bytes });
}

fn body(a: &App) -> Rect {
    a.frame.pane(a.ws.focused()).unwrap().body
}

/// Titles of the tabs of each pane, without file icons.
pub(crate) fn tabs(a: &App) -> Vec<Vec<String>> {
    let title = |t: &clycody_layout::Tab| {
        let title = a.tab_info(t.content).title;
        title.trim_start_matches(['¶', '◆', ' ']).to_string()
    };
    let pane = |p: &clycody_layout::Pane| p.tabs.iter().map(title).collect();
    a.ws.panes().map(pane).collect()
}

/// Adds a running agent in the focused launcher, installed here or not.
fn start_agent(a: &mut App, label: &str) -> TermId {
    key(a, "alt+shift+a");
    let id = a.fake_agent(label);
    a.prepare(Rect::new(0, 0, W, H));
    id
}

/// App with notes.txt open and one shell, both on screen.
pub(crate) fn with_shell(tag: &str) -> (App, TermId) {
    let (mut a, d) = app(tag);
    a.open_path(&d.join("notes.txt")).unwrap();
    key(&mut a, "alt+t");
    let id = a.terms.shell.unwrap();
    output(&mut a, id, b"\x1b]2;sh\x07");
    a.term_out.clear();
    (a, id)
}

#[test]
fn a_terminal_tab_runs_a_shell() {
    let (mut a, d) = app("term");
    a.open_path(&d.join("notes.txt")).unwrap();
    let bar = |a: &App| -> String { a.status_items().into_iter().map(|i| i.1).collect() };
    assert!(bar(&a).contains(" ⌨  ✦  ± Git "), "{}", bar(&a));
    a.prepare(Rect::new(0, 0, 120, H));
    assert!(bar(&a).contains(" ⌨ Terminal  ✦ Agents "));
    a.prepare(Rect::new(0, 0, W, H));

    // The status button opens a shell below the document.
    let t = status_rect(&a, StatusItem::Terminal);
    click(&mut a, t.x + 1, t.y);
    assert!(a.terminal_has_keys() && !a.ws.bottom.open);
    assert_eq!(a.ws.panes().count(), 2);
    let spawn = a.term_out.iter().find_map(|r| match r {
        TermRequest::Spawn { id, spec } => Some((*id, spec.clone())),
        _ => None,
    });
    let (id, spec) = spawn.expect("a shell is started");
    assert_eq!(spec.command, None, "the user's shell");
    assert_eq!(spec.cwd, d);
    let area = body(&a);
    let (rows, cols) = (area.h, area.w);
    assert!(a.term_out.contains(&TermRequest::Resize { id, rows, cols }));
    assert_eq!(a.shown_session().unwrap().emu.size(), (rows, cols));
    a.term_out.clear();

    // Output shows in the tab, with colours; the cursor sits after the prompt.
    output(&mut a, id, b"hello \x1b[32mworld\x1b[0m\r\n$ ");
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

    // Programs' queries are answered.
    output(&mut a, id, b"\x1b[6n");
    assert_eq!(term_inputs(&mut a), vec![b"\x1b[2;3R".to_vec()]);
    // Pastes are bracketed when the shell asks.
    output(&mut a, id, b"\x1b[?2004h");
    a.handle(InputEvent::Paste("echo hi\n".into()));
    assert_eq!(
        term_inputs(&mut a),
        vec![b"\x1b[200~echo hi\r\x1b[201~".to_vec()]
    );

    // Select with the mouse; Ctrl+C then copies instead of interrupting.
    mouse(&mut a, MouseKind::Down(LEFT), area.x, area.y, Mods::NONE);
    mouse(
        &mut a,
        MouseKind::Drag(LEFT),
        area.x + 4,
        area.y,
        Mods::NONE,
    );
    mouse(&mut a, MouseKind::Up(LEFT), area.x + 4, area.y, Mods::NONE);
    key(&mut a, "ctrl+c");
    assert_eq!(a.clipboard, "hello");
    assert!(term_inputs(&mut a).is_empty());

    // The wheel scrolls the history.
    for i in 0..40 {
        output(&mut a, id, format!("line {i}\r\n").as_bytes());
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
    let back = a.shown_session().unwrap().emu.scrollback();
    assert_eq!(back, 0, "typing returns to the live screen");
}

#[test]
fn keys_go_to_the_program_except_layout_chords() {
    let (mut a, _) = with_shell("term-keys");
    typ(&mut a, "l");
    for k in [
        "enter", "ctrl+c", "ctrl+s", "up", "ctrl+w", "ctrl+b", "ctrl+j", "alt+.",
    ] {
        key(&mut a, k);
    }
    let want: [&[u8]; 9] = [
        b"l",
        b"\r",
        &[3],
        &[19],
        b"\x1b[A",
        &[23],
        &[2],
        b"\n",
        b"\x1b.",
    ];
    assert_eq!(term_inputs(&mut a), want);
    assert!(a.ws.left.open && !a.ws.bottom.open);

    // Alt+arrows leave the tab like any other; the tab can be moved.
    key(&mut a, "alt+up");
    assert!(!a.terminal_has_keys());
    key(&mut a, "alt+down");
    assert!(a.terminal_has_keys());
    key(&mut a, "ctrl+alt+up");
    assert_eq!(tabs(&a), [["notes.txt", "⌨ sh"]]);
    key(&mut a, "ctrl+pageup");
    assert_eq!(active_text(&a), "alpha beta\ngamma\n");
    key(&mut a, "ctrl+pagedown");
    assert!(a.terminal_has_keys());
    assert!(term_inputs(&mut a).is_empty());
}

#[test]
fn terminal_tabs_move_split_and_close() {
    let (mut a, first) = with_shell("term-tabs");
    // A second one opens beside the first.
    key(&mut a, "alt+shift+t");
    let second = a.terms.shell.unwrap();
    output(&mut a, second, b"\x1b]2;two\x07");
    assert_eq!(tabs(&a), [vec!["notes.txt"], vec!["⌨ sh", "⌨ two"]]);

    // Drag it by its tab to the right edge of the document.
    a.term_out.clear();
    a.prepare(Rect::new(0, 0, W, H));
    let from = a.frame.panes[1].tabs[1].rect;
    let to = a.frame.panes[0].body;
    mouse(
        &mut a,
        MouseKind::Down(LEFT),
        from.x + 1,
        from.y,
        Mods::NONE,
    );
    let (x, y) = (to.right() - 2, to.y + to.h / 2);
    mouse(&mut a, MouseKind::Drag(LEFT), x, y, Mods::NONE);
    mouse(&mut a, MouseKind::Up(LEFT), x, y, Mods::NONE);
    assert_eq!(tabs(&a), [vec!["notes.txt"], vec!["⌨ two"], vec!["⌨ sh"]]);
    let b = body(&a);
    assert_eq!(a.shown_session().unwrap().emu.size(), (b.h, b.w));
    assert!(
        !a.term_out
            .iter()
            .any(|r| matches!(r, TermRequest::Kill { .. } | TermRequest::Spawn { .. }))
    );

    // Splitting a terminal starts another: one program has one screen.
    a.term_out.clear();
    key(&mut a, "alt+shift+h");
    assert_eq!(a.terms.sessions.len(), 3);
    assert_eq!(a.ws.panes().count(), 4);
    assert!(a.terminal_has_keys());

    // The close button, the key and the middle button end the program.
    key(&mut a, "alt+shift+w");
    assert_eq!(a.terms.sessions.len(), 2);
    for id in [second, first] {
        let content = TabContent::Session(id.0);
        let tab =
            a.ws.tabs()
                .find(|(_, t)| t.content == content)
                .unwrap()
                .1
                .id;
        let slots = a.frame.panes.iter().flat_map(|p| &p.tabs);
        let close = slots.into_iter().find(|s| s.tab == tab).unwrap().close;
        click(&mut a, close.x, close.y);
        assert!(a.term_out.contains(&TermRequest::Kill { id }));
    }
    assert!(a.terms.sessions.is_empty());
    assert_eq!(tabs(&a), [["notes.txt"]]);
}

#[test]
fn tools_open_around_the_document_where_there_is_room() {
    const WIDE: u16 = 200;
    let (mut a, d) = app("tools-wide");
    let text = "word word word\n".repeat(200);
    fs::write(d.join("t.txt"), text).unwrap();
    a.open_path(&d.join("t.txt")).unwrap();
    let wide = |a: &mut App| a.prepare(Rect::new(0, 0, WIDE, H));
    wide(&mut a);
    a.run(Action::TerminalToggle);
    wide(&mut a);
    a.run(Action::AgentsToggle);
    wide(&mut a);
    let rects = a.frame.pane_rects();
    let [(_, doc), (_, agents), (_, term)] = rects[..] else {
        panic!("{rects:?}")
    };
    assert_eq!((agents.y, agents.x), (doc.y, doc.right() + 1));
    assert!(
        term.y > doc.y && term.w > doc.w,
        "the terminal is not split"
    );

    // A tab can be dropped on the minimap or scrollbar at the right edge.
    let tab = a.frame.panes[2].tabs[0].rect;
    let (x, y) = (doc.right() - 1, doc.y + 8);
    assert!(a.bars().iter().any(|b| b.rect.contains(x, y)));
    for (kind, x, y) in [
        (MouseKind::Down(LEFT), tab.x + 1, tab.y),
        (MouseKind::Drag(LEFT), x, y),
        (MouseKind::Up(LEFT), x, y),
    ] {
        let mods = Mods::NONE;
        let (col, row) = (x, y);
        a.handle(InputEvent::Mouse(MouseInput {
            kind,
            col,
            row,
            mods,
        }));
        wide(&mut a);
    }
    let order: Vec<_> = a.ws.panes().map(|p| p.tabs[0].content).collect();
    assert!(matches!(
        order[..],
        [
            TabContent::Document(_),
            TabContent::Session(_),
            TabContent::Agents
        ]
    ));
}

#[test]
fn toggling_returns_to_the_document() {
    let (mut a, id) = with_shell("term-toggle");
    key(&mut a, "alt+t");
    assert_eq!(active_text(&a), "alpha beta\ngamma\n");
    assert_eq!(a.terms.sessions.len(), 1, "still running");
    let t = status_rect(&a, StatusItem::Terminal);
    click(&mut a, t.x + 1, t.y);
    assert!(a.terminal_has_keys());
    assert_eq!(a.terms.sessions.len(), 1, "no new shell");
    // From the explorer it gives the terminal the keyboard.
    a.focus = Focus::Explorer;
    key(&mut a, "alt+t");
    assert!(a.terminal_has_keys());

    // Files opened meanwhile do not land among the terminals.
    let main = a.root.join("src/main.rs");
    a.open_path(&main).unwrap();
    assert_eq!(tabs(&a), [vec!["notes.txt", "main.rs"], vec!["⌨ sh"]]);

    // A shell that exits says so; Enter closes its tab.
    key(&mut a, "alt+t");
    a.term_event(TermEvent::Exited {
        id,
        code: Some(1),
        error: None,
    });
    let s = screen(&mut a);
    assert!(s.iter().any(|l| l.contains("Process exited with code 1")));
    assert_eq!(tabs(&a)[1], ["◌ sh"]);
    a.term_out.clear();
    typ(&mut a, "x");
    assert!(
        term_inputs(&mut a).is_empty(),
        "nothing goes to a dead process"
    );
    key(&mut a, "enter");
    assert_eq!(tabs(&a), [["notes.txt", "main.rs"]]);
}

#[test]
fn long_titles_are_cut() {
    let (mut a, id) = with_shell("term-title");
    output(
        &mut a,
        id,
        "\x1b]2;me@host: ~/some/世界/very/long/path\x07".as_bytes(),
    );
    let title = &tabs(&a)[1][0];
    assert!(
        title.starts_with("⌨ me@host") && title.ends_with('…'),
        "{title}"
    );
    assert!(unicode_width::UnicodeWidthStr::width(title.as_str()) <= 26);
}

#[test]
fn the_agents_tab_launches_agent_clis() {
    let (mut a, d) = app("agents");
    a.open_path(&d.join("notes.txt")).unwrap();
    let b = status_rect(&a, StatusItem::Agents);
    click(&mut a, b.x + 1, b.y);
    assert!(a.term_out.is_empty(), "the list starts nothing by itself");
    let s = screen(&mut a);
    for text in ["Start an agent", "Claude Code", "Codex"] {
        assert!(s.iter().any(|l| l.contains(text)), "{s:#?}");
    }
    assert_eq!(tabs(&a), [["notes.txt", "✦ Agents"]], "too narrow to split");
    let entries = agent_entries();
    // A missing agent explains itself.
    if let Some(i) = entries.iter().position(|e| !e.installed) {
        a.terms.launcher = i;
        key(&mut a, "enter");
        assert!(status(&a).0.contains("not installed"));
        assert!(a.term_out.is_empty());
    }
    // An installed one takes the place of the list (clicking its row).
    if let Some(i) = entries.iter().position(|e| e.installed) {
        let row = launcher_row(body(&a), i).unwrap();
        click(&mut a, row.x + 3, row.y);
        let cmd = a.term_out.iter().find_map(|r| match r {
            TermRequest::Spawn { spec, .. } => spec.command.clone(),
            _ => None,
        });
        assert_eq!(cmd.as_deref(), Some(entries[i].command.as_str()));
        assert_eq!(tabs(&a)[0][1], format!("✦ {}", entries[i].title));
        assert!(screen(&mut a)[H as usize - 1].contains(" ✦ 1 "));
        let id = a.terms.agent.unwrap();
        a.close_session(id);
        key(&mut a, "alt+a");
    }
    // The keyboard: Up/Down pick, Esc goes back, Ctrl+W closes the tab.
    key(&mut a, "down");
    key(&mut a, "esc");
    assert_eq!(active_text(&a), "alpha beta\ngamma\n");
    key(&mut a, "alt+a");
    assert_eq!(tabs(&a)[0].len(), 2, "the same list");
    key(&mut a, "ctrl+w");
    assert_eq!(tabs(&a), [["notes.txt"]]);
}

#[test]
fn a_working_agent_is_not_closed_by_accident() {
    let (mut a, d) = app("agents-close");
    a.open_path(&d.join("notes.txt")).unwrap();
    let one = start_agent(&mut a, "One");
    let two = start_agent(&mut a, "Two");
    assert_eq!(tabs(&a), [["notes.txt", "✦ One", "✦ Two"]]);
    let count = |a: &App| a.terms.sessions.len();

    key(&mut a, "alt+shift+w");
    assert!(status(&a).0.contains("Two is still running"));
    // Typing to it forgets the question.
    typ(&mut a, "y");
    key(&mut a, "alt+shift+w");
    assert_eq!(count(&a), 2);
    key(&mut a, "alt+shift+w");
    assert_eq!(
        a.terms
            .sessions
            .iter()
            .map(|s: &TermSession| s.id)
            .collect::<Vec<_>>(),
        [one]
    );
    assert!(a.term_out.contains(&TermRequest::Kill { id: two }));

    // Alt+A shows the remaining one; a finished one closes at once.
    key(&mut a, "alt+a");
    assert!(a.active_editor().is_some());
    key(&mut a, "alt+a");
    assert_eq!(a.shown_session().unwrap().id, one);
    a.term_event(TermEvent::Exited {
        id: one,
        code: Some(0),
        error: None,
    });
    key(&mut a, "ctrl+w");
    assert_eq!(count(&a), 0);
}
