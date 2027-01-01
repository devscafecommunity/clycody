//! The command center, end to end.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use clycody_layout::{Action, Rect};

use crate::app::{App, Focus, PaletteAction};
use crate::app_tests::{H, W, active_text, app, click, key, screen, typ};
use crate::center::COMMAND_SECTIONS;
use crate::quick::{QUICK, buttons};
use crate::sessions_tests::with_shell;

fn open(a: &mut App) {
    key(a, "ctrl+t");
    key(a, "g");
    assert!(a.in_center());
}

fn selected(a: &App) -> (String, PaletteAction) {
    let p = a.palette.as_ref().unwrap();
    let item = &p.items[p.palette.selected];
    (item.label.clone(), item.action.clone())
}

/// Lets the app save settings, in a file of its own.
fn with_settings(a: &mut App, d: &Path) -> std::path::PathBuf {
    let user = d.join("user.toml");
    fs::write(&user, "# mine\n").unwrap();
    let src = clycody_config::ConfigSources::new(Some(user.clone()), d, &[]).unwrap();
    a.configure(src.load());
    a.set_config_sources(src);
    user
}

#[test]
fn every_command_is_in_one_section() {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for prefix in COMMAND_SECTIONS.iter().flat_map(|(_, p)| *p) {
        *count.entry(prefix).or_default() += 1;
    }
    for a in Action::ALL {
        let prefix = a.id().split('.').next().unwrap();
        assert_eq!(count.get(prefix), Some(&1), "{}", a.id());
    }
}

#[test]
fn lists_everything_in_sections() {
    let (mut a, d) = app("center-browse");
    a.open_path(&d.join("notes.txt")).unwrap();
    a.open_path(&d.join("src/main.rs")).unwrap();
    open(&mut a);
    let rect = a.palette.as_ref().unwrap().rect;
    let area = Rect::new(0, 0, W, H);
    assert_eq!(rect, area.centered(rect.w, rect.h), "in the middle");
    let s = screen(&mut a);
    for text in [
        "Command Center",
        "Open tabs",
        "current",
        "Tabs and layout",
        "Esc close",
    ] {
        assert!(s.iter().any(|l| l.contains(text)), "{text}: {s:?}");
    }
    assert!(selected(&a).0.contains("notes.txt"), "not the title");
    key(&mut a, "up");
    assert!(selected(&a).0.contains("notes.txt"));
    key(&mut a, "down");
    key(&mut a, "down");
    assert!(
        matches!(selected(&a).1, PaletteAction::Run(_)),
        "over the title"
    );
    key(&mut a, "up");
    assert!(selected(&a).0.contains("main.rs"));

    // Tab goes through the sections and around.
    let sections = a.palette.as_ref().unwrap().items.iter();
    let n = sections
        .filter(|i| i.action == PaletteAction::Heading)
        .count();
    assert!(n >= 9, "{n}");
    for _ in 0..n {
        key(&mut a, "tab");
        assert_ne!(selected(&a).1, PaletteAction::Heading);
    }
    assert!(selected(&a).0.contains("notes.txt"));
    key(&mut a, "backtab");
    assert!(selected(&a).0.starts_with("Theme: "));
    key(&mut a, "pagedown");
    key(&mut a, "pagedown");
    assert_ne!(selected(&a).1, PaletteAction::Heading);
    key(&mut a, "tab");
    key(&mut a, "enter");
    assert_eq!(active_text(&a), "alpha beta\ngamma\n", "went to the tab");
    assert!(a.palette.is_none() && a.focus == Focus::Editor);
}

#[test]
fn finds_commands_files_and_tabs() {
    let (mut a, d) = app("center-find");
    a.set_files(vec!["notes.txt".into(), "src/main.rs".into()]);
    a.open_path(&d.join("notes.txt")).unwrap();
    open(&mut a);
    typ(&mut a, "split right");
    assert_eq!(selected(&a).1, PaletteAction::Run(Action::SplitVertical));
    assert!(screen(&mut a).concat().contains("Ctrl+\\"), "with its keys");
    key(&mut a, "enter");
    assert_eq!(a.ws.panes().count(), 2);

    open(&mut a);
    typ(&mut a, "main.rs");
    assert_eq!(
        selected(&a).1,
        PaletteAction::OpenFile("src/main.rs".into())
    );
    key(&mut a, "enter");
    assert!(active_text(&a).starts_with("fn main"));

    open(&mut a);
    typ(&mut a, "qqqzzz");
    assert_eq!(selected(&a).1, PaletteAction::None);
    key(&mut a, "enter");
    assert!(a.palette.is_some());
    // A click outside closes; the line prefix works here too.
    click(&mut a, 0, 0);
    assert!(a.palette.is_none());
    open(&mut a);
    typ(&mut a, ":2");
    assert_eq!(selected(&a).1, PaletteAction::GotoLine(1, 0));
}

#[test]
fn changes_settings_and_themes_in_place() {
    let (mut a, d) = app("center-settings");
    let user = with_settings(&mut a, &d);
    a.open_path(&d.join("notes.txt")).unwrap();
    open(&mut a);
    typ(&mut a, "minimap");
    while !matches!(selected(&a).1, PaletteAction::Setting(_)) {
        key(&mut a, "down");
    }
    let before = selected(&a);
    assert!(a.cfg.minimap);
    key(&mut a, "enter");
    assert!(!a.cfg.minimap);
    assert_eq!(selected(&a), before, "still open, on the same row");
    assert!(
        fs::read_to_string(&user)
            .unwrap()
            .contains("minimap = false")
    );
    key(&mut a, "enter");
    assert!(a.cfg.minimap);

    for _ in 0.."minimap".len() {
        key(&mut a, "backspace");
    }
    typ(&mut a, "theme dracula");
    assert_eq!(selected(&a).1, PaletteAction::Theme("dracula".into()));
    key(&mut a, "enter");
    assert_eq!(a.settings().appearance.theme, "dracula");
    assert!(a.palette.is_some());
    key(&mut a, "esc");

    // A number needs the settings window.
    open(&mut a);
    typ(&mut a, "tab size");
    assert_eq!(
        selected(&a).1,
        PaletteAction::Setting("editor.tab_size".into())
    );
    key(&mut a, "enter");
    assert!(a.palette.is_none() && a.settings_ui.is_some());

    // Nowhere to save: say so.
    let (mut a, _) = app("center-unsaved");
    open(&mut a);
    typ(&mut a, "theme dracula");
    key(&mut a, "enter");
    assert!(a.status.as_ref().is_some_and(|s| s.warn));
}

#[test]
fn small_screens() {
    let (mut a, _) = app("center-small");
    a.run(Action::CommandCenter);
    for (w, h) in [(1, 1), (10, 3), (30, 8), (200, 60)] {
        let area = ratatui::layout::Rect::new(0, 0, w, h);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        a.prepare(Rect::new(0, 0, w, h));
        crate::view::draw(&mut buf, &a);
        a.palette_move(5);
        a.palette_section(true);
    }
}

#[test]
fn arrows_reach_the_quick_actions() {
    let (mut a, d) = app("quick-keys");
    a.open_path(&d.join("notes.txt")).unwrap();
    open(&mut a);
    let quick = |a: &App| a.palette.as_ref().unwrap().quick;
    let row = selected(&a);
    key(&mut a, "right");
    assert_eq!(quick(&a), Some(0));
    assert!(screen(&mut a).concat().contains("Search everywhere"));
    for (k, want) in [
        ("down", 1),
        ("down", 2),
        ("down", 3),
        ("down", 4),
        ("down", 5),
        ("down", 0),
        ("up", 5),
    ] {
        key(&mut a, k);
        assert_eq!(quick(&a), Some(want));
    }
    assert_eq!(selected(&a), row, "the list stays where it was");
    for back in ["left", "right", "tab"] {
        key(&mut a, back);
        assert_eq!(quick(&a), None);
        key(&mut a, "left");
        assert!(quick(&a).is_some(), "either arrow goes over");
    }
    // Typing searches from there too.
    typ(&mut a, "split right");
    assert_eq!(quick(&a), None);
    assert_eq!(selected(&a).1, PaletteAction::Run(Action::SplitVertical));
    key(&mut a, "right");
    key(&mut a, "enter");
    assert!(a.palette.is_none() && a.search_has_keys());
}

#[test]
fn quick_actions_by_mouse() {
    let (mut a, _) = app("quick-mouse");
    for (i, q) in QUICK.iter().enumerate().skip(1) {
        open(&mut a);
        let bar = a.palette.as_ref().unwrap().bar;
        let (_, rect) = buttons(bar).nth(i).unwrap();
        // The blank row below belongs to the button.
        click(&mut a, rect.x, rect.bottom() - 1);
        assert!(a.palette.is_none(), "{}", q.label);
    }
    let shown = screen(&mut a).concat();
    assert_eq!(a.terms.sessions.len(), 1, "one terminal");
    assert!(shown.contains("Agents"));
}

#[test]
fn going_to_the_agents_never_leaves_them() {
    let (mut a, _) = with_shell("quick-agents");
    for _ in 0..2 {
        a.run(Action::AgentsFocus);
        let active = a.ws.active_tab().unwrap().content;
        assert_eq!(active, clycody_layout::TabContent::Agents);
    }
}

#[test]
fn text_below_leaves_no_style_behind() {
    use ratatui::style::{Modifier, Style};
    let (mut a, _) = app("center-style");
    a.run(Action::CommandCenter);
    a.prepare(Rect::new(0, 0, W, H));
    let area = ratatui::layout::Rect::new(0, 0, W, H);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    buf.set_style(area, Style::new().add_modifier(Modifier::ITALIC));
    crate::view::draw(&mut buf, &a);
    let rect = a.palette.as_ref().unwrap().rect;
    for y in rect.y + 1..rect.bottom() - 1 {
        for x in rect.x + 1..rect.right() - 1 {
            assert!(!buf[(x, y)].modifier.contains(Modifier::ITALIC), "{x},{y}");
        }
    }
}
