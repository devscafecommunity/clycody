//! The magic key, end to end.

use clycody_layout::{Direction, Key, Mods, PaneId, Rect};

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, click, key, screen, typ};
use crate::arrange::DropTarget;
use crate::sessions_tests::{tabs, with_shell};

/// Two documents in one group, `main.rs` active.
fn two(tag: &str) -> App {
    let (mut a, d) = app(tag);
    a.open_path(&d.join("notes.txt")).unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    a
}

fn target(a: &App) -> Option<DropTarget> {
    a.magic_landing().unwrap().target
}

fn split(pane: PaneId, dir: Direction) -> Option<DropTarget> {
    Some(DropTarget::Split { pane, dir })
}

#[test]
fn outlines_the_tab_and_moves_it_on_enter() {
    let mut a = two("magic-move");
    let text = active_text(&a);
    let left = a.ws.focused();
    key(&mut a, "ctrl+j");
    assert_eq!(target(&a), None, "it starts where it is");
    let s = screen(&mut a);
    let body = a.frame.pane(left).unwrap().rect.take_top(1).1;
    let (top, bottom) = (&s[body.y as usize], &s[body.bottom() as usize - 1]);
    assert!(top.contains("┌ ") && top.contains("main.rs ─"), "{top}");
    assert!(bottom.contains("└─"), "{bottom}");
    assert!(s[H as usize - 1].contains("Enter move"));

    key(&mut a, "right");
    assert_eq!(target(&a), split(left, Direction::Right));
    assert_eq!(tabs(&a).len(), 1, "nothing moves before Enter");
    // Opposite arrow: back to where it was. Another one: that side.
    key(&mut a, "left");
    assert_eq!(target(&a), None);
    key(&mut a, "left");
    key(&mut a, "ctrl+down");
    assert_eq!(target(&a), split(left, Direction::Down), "Ctrl still held");
    key(&mut a, "right");
    key(&mut a, "enter");
    assert!(a.magic.is_none());
    assert_eq!(tabs(&a), [["notes.txt"], ["main.rs"]]);
    assert_eq!(active_text(&a), text, "no key reached the file");

    // It is alone now: the arrow goes straight to the group beside it.
    let right = a.ws.focused();
    assert_ne!(right, left);
    key(&mut a, "ctrl+j");
    key(&mut a, "right");
    assert_eq!(target(&a), None, "nothing there");
    key(&mut a, "left");
    let index = 1;
    assert_eq!(target(&a), Some(DropTarget::Into { pane: left, index }));
    // And through it to its far side, and back.
    key(&mut a, "left");
    assert_eq!(target(&a), split(left, Direction::Left));
    key(&mut a, "right");
    key(&mut a, "tab");
    let first = DropTarget::Into {
        pane: left,
        index: 0,
    };
    assert_eq!(target(&a), Some(first));
    key(&mut a, "enter");
    assert_eq!(tabs(&a), [["main.rs", "notes.txt"]]);
}

#[test]
fn tab_reorders_within_the_group() {
    let mut a = two("magic-order");
    key(&mut a, "ctrl+j");
    key(&mut a, "backtab");
    assert!(a.magic_landing().unwrap().caret.is_some());
    assert!(screen(&mut a).concat().contains('▌'));
    key(&mut a, "tab");
    assert_eq!(target(&a), None);
    key(&mut a, "tab");
    key(&mut a, "enter");
    assert_eq!(tabs(&a), [["main.rs", "notes.txt"]], "wraps around");
}

#[test]
fn other_input_ends_it_without_moving() {
    let mut a = two("magic-end");
    let text = active_text(&a);
    let before = tabs(&a);
    for end in ["esc", "ctrl+b"] {
        key(&mut a, "ctrl+j");
        key(&mut a, "right");
        key(&mut a, end);
        assert!(a.magic.is_none(), "{end}");
    }
    assert!(!a.ws.left.open, "the shortcut still ran");
    assert_eq!(active_text(&a), text);
    // A letter is not lost.
    key(&mut a, "ctrl+j");
    typ(&mut a, "x");
    assert_eq!(active_text(&a), format!("x{text}"));
    key(&mut a, "ctrl+j");
    let body = a.frame.panes[0].body;
    click(&mut a, body.x + 8, body.y);
    assert!(a.magic.is_none());
    assert_eq!(tabs(&a), before);
}

#[test]
fn j_opens_the_bottom_panel() {
    let mut a = two("magic-panel");
    for second in ["ctrl+j", "j"] {
        let open = a.ws.bottom.open;
        key(&mut a, "ctrl+j");
        key(&mut a, second);
        assert!(a.ws.bottom.open != open && a.magic.is_none(), "{second}");
    }
    let mut seen = std::collections::HashSet::new();
    for (c, ..) in crate::magic::COMMANDS {
        assert!(seen.insert(c), "{c} twice");
        let chord = clycody_layout::Chord::new(Mods::NONE, Key::Char(*c));
        assert_eq!(chord.key, Key::Char(*c), "lower case");
    }
    while a.ws.active_tab().is_some() {
        key(&mut a, "ctrl+w");
    }
    key(&mut a, "ctrl+j");
    assert!(a.magic.is_none(), "no tab to move");
}

#[test]
fn moves_a_terminal_without_typing_into_it() {
    let (mut a, _) = with_shell("magic-term");
    assert_eq!(tabs(&a), [["notes.txt"], ["⌨ sh"]]);
    // `Ctrl+J` is the program's.
    key(&mut a, "ctrl+j");
    assert!(a.magic.is_none());
    a.term_out.clear();
    key(&mut a, "alt+shift+j");
    key(&mut a, "up");
    key(&mut a, "right");
    key(&mut a, "enter");
    assert_eq!(tabs(&a), [["notes.txt"], ["⌨ sh"]]);
    let panes = &a.frame.panes;
    assert_eq!(panes[0].rect.y, panes[1].rect.y, "side by side now");
    assert!(a.terminal_has_keys());
    let typed = a
        .term_out
        .iter()
        .any(|c| matches!(c, crate::sessions::TermRequest::Input { .. }));
    assert!(!typed, "nothing reached the shell");

    // The tab goes away while it is being moved.
    key(&mut a, "alt+shift+j");
    a.run(clycody_layout::Action::TabClose);
    a.prepare(Rect::new(0, 0, W, H));
    assert!(a.magic.is_none());
}
