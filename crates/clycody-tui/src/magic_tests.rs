//! The magic key, end to end.

use std::time::{Duration, Instant};

use clycody_layout::{Direction, Key, Mods, PaneId, Rect};

use crate::app::{App, Focus};
use crate::app_tests::{H, W, active_text, app, click, key, screen, typ};
use crate::arrange::DropTarget;
use crate::sessions::TermRequest;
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
    a.magic_target()
}

fn split(pane: PaneId, dir: Direction) -> Option<DropTarget> {
    Some(DropTarget::Split { pane, dir })
}

#[test]
fn outlines_the_tab_and_moves_it_on_enter() {
    let mut a = two("magic-move");
    let text = active_text(&a);
    let left = a.ws.focused();
    key(&mut a, "ctrl+t");
    assert_eq!(target(&a), None, "it starts where it is");
    let s = screen(&mut a);
    let body = a.frame.pane(left).unwrap().rect.take_top(1).1;
    let (top, bottom) = (&s[body.y as usize], &s[body.bottom() as usize - 1]);
    assert!(top.contains("┌ ") && top.contains("main.rs ─"), "{top}");
    assert!(bottom.contains("└─"), "{bottom}");
    assert!(
        s[H as usize - 1].contains("Enter ok"),
        "{}",
        s[H as usize - 1]
    );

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
    key(&mut a, "ctrl+t");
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
    key(&mut a, "ctrl+t");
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
        key(&mut a, "ctrl+t");
        key(&mut a, "right");
        key(&mut a, end);
        assert!(a.magic.is_none(), "{end}");
    }
    assert!(!a.ws.left.open, "the shortcut still ran");
    assert_eq!(active_text(&a), text);
    // A letter is not lost.
    key(&mut a, "ctrl+t");
    typ(&mut a, "q");
    assert_eq!(active_text(&a), format!("q{text}"));
    key(&mut a, "ctrl+t");
    let body = a.frame.panes[0].body;
    click(&mut a, body.x + 8, body.y);
    assert!(a.magic.is_none());
    assert_eq!(tabs(&a), before);
}

#[test]
fn j_toggles_the_bottom_panel() {
    let mut a = two("magic-panel");
    for second in ["ctrl+j", "j"] {
        let open = a.ws.bottom.open;
        if second == "j" {
            key(&mut a, "ctrl+t");
        }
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
    key(&mut a, "ctrl+t");
    // No tab to move, but the commands still work.
    key(&mut a, "right");
    key(&mut a, "s");
    assert!(a.magic.is_none() && a.status.is_some());
    key(&mut a, "ctrl+t");
    key(&mut a, "g");
    assert!(a.in_center());
}

#[test]
fn moves_a_terminal_without_typing_into_it() {
    let (mut a, _) = with_shell("magic-term");
    assert_eq!(tabs(&a), [["notes.txt"], ["⌨ sh"]]);
    a.term_out.clear();
    key(&mut a, "ctrl+t");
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
        .any(|c| matches!(c, TermRequest::Input { .. }));
    assert!(!typed, "nothing reached the shell");

    // The tab goes away while it is being moved.
    key(&mut a, "ctrl+t");
    a.run(clycody_layout::Action::TabClose);
    a.prepare(Rect::new(0, 0, W, H));
    assert!(a.magic.is_none());
}

#[test]
fn x_closes_the_tab() {
    let mut a = two("magic-close");
    key(&mut a, "ctrl+t");
    key(&mut a, "x");
    assert_eq!(tabs(&a), [["notes.txt"]]);
    // Unsaved changes ask for a second time, here as with Ctrl+W.
    typ(&mut a, "new ");
    for left in [1, 0] {
        key(&mut a, "ctrl+t");
        key(&mut a, "ctrl+x");
        assert_eq!(a.ws.tabs().count(), left);
    }
}

#[test]
fn z_gives_the_tab_the_whole_screen() {
    let mut a = two("magic-zoom");
    key(&mut a, "ctrl+alt+right");
    key(&mut a, "ctrl+j");
    let before = a.frame.pane_rects();
    let zoom = |a: &mut App| {
        key(a, "ctrl+t");
        key(a, "z");
    };
    zoom(&mut a);
    assert_eq!(a.frame.panes.len(), 1);
    assert_eq!(a.frame.panes[0].rect, Rect::new(0, 0, W, H - 1));
    assert!(screen(&mut a)[H as usize - 1].contains("FULL"));
    typ(&mut a, "x");
    zoom(&mut a);
    assert_eq!(a.frame.pane_rects(), before);
    assert!(a.ws.left.open && a.ws.bottom.open);

    // Going somewhere else ends it: a group, the explorer, a move.
    for leave in ["alt+left", "ctrl+b", "ctrl+shift+e", "ctrl+alt+left"] {
        zoom(&mut a);
        assert!(a.ws.zoomed().is_some(), "{leave}");
        key(&mut a, leave);
        assert!(a.ws.zoomed().is_none(), "{leave}");
        assert!(a.ws.left.open && a.ws.bottom.open, "{leave}");
        a.ws.focus(a.ws.panes().last().unwrap().id);
        a.focus = Focus::Editor;
    }
    assert_eq!(a.ws.panes().count(), 1, "it joined the other group");
}

#[test]
fn s_swaps_two_tabs() {
    let mut a = two("magic-swap");
    key(&mut a, "ctrl+t");
    key(&mut a, "s");
    let s = screen(&mut a);
    assert!(s.concat().contains("main.rs ↔ ¶ notes.txt"), "{s:?}");
    key(&mut a, "esc");
    assert_eq!(tabs(&a), [["notes.txt", "main.rs"]]);
    key(&mut a, "ctrl+t");
    key(&mut a, "s");
    key(&mut a, "enter");
    assert_eq!(tabs(&a), [["main.rs", "notes.txt"]]);

    // Between groups: each tab takes the other's place.
    let d = a.root.clone();
    std::fs::write(d.join("c.txt"), "c").unwrap();
    a.open_path(&d.join("c.txt")).unwrap();
    key(&mut a, "ctrl+alt+right");
    assert_eq!(tabs(&a).concat(), ["main.rs", "notes.txt", "c.txt"]);
    let text = active_text(&a);
    key(&mut a, "ctrl+t");
    key(&mut a, "s");
    let with = |a: &App| {
        a.magic_title(Rect::default())
            .unwrap()
            .replace(['¶', '◆', ' '], "")
    };
    let first = with(&a);
    key(&mut a, "right");
    key(&mut a, "left");
    key(&mut a, "left");
    assert_eq!(with(&a), "c.txt↔main.rs", "from {first}");
    key(&mut a, "tab");
    assert_eq!(with(&a), "c.txt↔notes.txt");
    key(&mut a, "enter");
    assert_eq!(tabs(&a).concat(), ["main.rs", "c.txt", "notes.txt"]);
    assert_eq!(active_text(&a), text, "the focus follows the tab");

    let (mut a, d) = app("magic-swap-one");
    a.open_path(&d.join("notes.txt")).unwrap();
    key(&mut a, "ctrl+t");
    key(&mut a, "s");
    assert!(a.magic.is_none() && a.status.is_some());
}

#[test]
fn r_resizes_until_enter_or_undoes_with_esc() {
    let mut a = two("magic-size");
    key(&mut a, "ctrl+alt+right");
    let width = |a: &App| a.frame.panes[0].rect.w;
    let before = width(&a);
    let start = |a: &mut App| {
        key(a, "ctrl+t");
        key(a, "r");
    };
    start(&mut a);
    key(&mut a, "right");
    key(&mut a, "right");
    assert_eq!(width(&a), before + 4);
    let body = a.frame.panes[1].body;
    let size = format!("{}×{}", body.w, body.h);
    assert!(screen(&mut a).concat().contains(&size), "{size}");
    key(&mut a, "esc");
    assert_eq!(width(&a), before);
    start(&mut a);
    key(&mut a, "left");
    key(&mut a, "enter");
    assert!(a.magic.is_none());
    assert_eq!(width(&a), before - 2);
    start(&mut a);
    key(&mut a, "=");
    assert_eq!(width(&a), before);
    key(&mut a, "enter");

    key(&mut a, "ctrl+alt+left");
    key(&mut a, "ctrl+b");
    start(&mut a);
    assert!(a.magic.is_none() && a.status.is_some(), "no border");
}

#[test]
fn space_focuses_the_next_window() {
    let mut a = two("magic-next");
    a.ws.left.open = false;
    key(&mut a, "ctrl+t");
    key(&mut a, "space");
    assert!(a.status.is_some(), "nowhere to go");
    key(&mut a, "ctrl+alt+right");
    key(&mut a, "alt+shift+h");
    let order = a.ws.tree.panes();
    assert_eq!((order.len(), a.ws.focused()), (3, order[2]));
    for want in [0, 1] {
        key(&mut a, "ctrl+t");
        key(&mut a, "space");
        assert_eq!(a.ws.focused(), order[want]);
        assert!(a.magic.is_none());
    }
    // Without Ctrl the next space is text.
    let text = active_text(&a);
    key(&mut a, "space");
    assert_eq!(active_text(&a).len(), text.len() + 1);

    // The explorer comes before the first group, while it is open.
    a.ws.left.open = true;
    a.ws.focus(order[2]);
    key(&mut a, "ctrl+t");
    key(&mut a, "space");
    assert_eq!(a.focus, Focus::Explorer);
    key(&mut a, "ctrl+t");
    key(&mut a, "space");
    assert_eq!((a.focus, a.ws.focused()), (Focus::Editor, order[0]));
}

#[test]
fn ctrl_space_alone_never_changes_window() {
    let mut a = two("magic-alone");
    key(&mut a, "ctrl+alt+right");
    for focus in [Focus::Editor, Focus::Explorer] {
        a.focus = focus;
        let before = (a.focus, a.ws.focused(), a.ws.tabs().count());
        for _ in 0..2 {
            key(&mut a, "ctrl+space");
            assert_eq!((a.focus, a.ws.focused(), a.ws.tabs().count()), before);
        }
    }
}

#[test]
fn holding_the_magic_key_goes_through_the_windows() {
    let mut a = two("magic-hold");
    key(&mut a, "ctrl+alt+right");
    let order = a.ws.tree.panes();
    let here = |a: &App| (a.focus, a.ws.focused());
    key(&mut a, "ctrl+t");
    // T held down too: the keyboard repeats it.
    a.magic.as_mut().unwrap().fresh = Instant::now().checked_sub(Duration::from_secs(1));
    for _ in 0..3 {
        key(&mut a, "ctrl+t");
        assert!(a.magic.is_some());
    }
    for _ in 0..2 {
        key(&mut a, "ctrl+space");
        assert_eq!(here(&a), (Focus::Explorer, order[1]));
        key(&mut a, "ctrl+space");
        assert_eq!(here(&a), (Focus::Editor, order[0]));
        key(&mut a, "ctrl+space");
        assert_eq!(here(&a), (Focus::Editor, order[1]));
    }
    assert!(a.completion.is_none());
    // Another key, or some time, ends it.
    key(&mut a, "right");
    key(&mut a, "ctrl+space");
    assert_eq!(here(&a), (Focus::Editor, order[1]));
    key(&mut a, "ctrl+t");
    key(&mut a, "ctrl+space");
    a.cycling = Instant::now().checked_sub(Duration::from_secs(9));
    key(&mut a, "ctrl+space");
    assert_eq!(a.focus, Focus::Explorer);
}

#[test]
fn twice_cancels_or_reaches_the_program() {
    let mut a = two("magic-twice");
    let text = active_text(&a);
    key(&mut a, "ctrl+t");
    key(&mut a, "right");
    key(&mut a, "ctrl+t");
    assert!(a.magic.is_none());
    assert_eq!((tabs(&a).len(), active_text(&a)), (1, text));

    let (mut a, _) = with_shell("magic-twice-term");
    let typed = |a: &mut App| -> Vec<u8> {
        let out = a.term_out.drain(..);
        out.filter_map(|r| match r {
            TermRequest::Input { bytes, .. } => Some(bytes),
            _ => None,
        })
        .flatten()
        .collect()
    };
    key(&mut a, "ctrl+t");
    assert!(a.magic.is_some() && typed(&mut a).is_empty());
    key(&mut a, "ctrl+t");
    assert!(a.magic.is_none());
    assert_eq!(typed(&mut a), [20]);
    key(&mut a, "ctrl+j");
    assert_eq!(typed(&mut a), b"\n", "a new line for the program");
}
