//! The command center, end to end.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use clycody_layout::{Action, Rect};

use crate::app::{App, Focus, PaletteAction};
use crate::app_tests::{H, W, active_text, app, click, key, screen, typ};
use crate::center::COMMAND_SECTIONS;

fn open(a: &mut App) {
    key(a, "ctrl+j");
    key(a, "k");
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
