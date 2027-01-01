//! Reloading tabs, end to end.

use std::fs;

use clycody_layout::{Action, Rect, TabContent};
use clycody_term::TermId;

use crate::app::App;
use crate::app_tests::{H, W, active_text, app, key, status, typ};
use crate::docker_ui::DockerRequest;
use crate::sessions::TermRequest;
use crate::sessions_tests::with_shell;

fn reload(a: &mut App) {
    key(a, "ctrl+t");
    key(a, "l");
}

fn session(a: &App) -> TermId {
    match a.ws.active_tab().unwrap().content {
        TabContent::Session(n) => TermId(n),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_file_changed_outside_is_read_again() {
    let (mut a, d) = app("reload-doc");
    let path = d.join("x.php");
    fs::write(&path, "one\ntwo\nthree\n").unwrap();
    a.open_path(&path).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    key(&mut a, "down");
    fs::write(&path, "zero\r\none\r\ntwo\r\nthree\r\n").unwrap();
    reload(&mut a);
    assert_eq!(active_text(&a), "zero\none\ntwo\nthree\n");
    let (_, tab, doc) = a.active_editor().unwrap();
    assert!(!a.docs[&doc].is_dirty());
    assert_eq!(a.views[&tab].sel.head, 9, "still at the start of `two`");
    assert!(status(&a).0.starts_with("Reloaded"));
    key(&mut a, "ctrl+s");
    assert!(fs::read_to_string(&path).unwrap().contains("\r\n"));
    key(&mut a, "ctrl+z");
    assert_eq!(active_text(&a), "one\ntwo\nthree\n");
}

#[test]
fn unsaved_changes_need_a_second_time() {
    let (mut a, d) = app("reload-dirty");
    let path = d.join("x.txt");
    fs::write(&path, "disk").unwrap();
    a.open_path(&path).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    typ(&mut a, "mine ");
    reload(&mut a);
    assert_eq!(active_text(&a), "mine disk");
    assert!(status(&a).0.contains("again to confirm"));
    reload(&mut a);
    assert_eq!(active_text(&a), "disk");
    typ(&mut a, "x");
    fs::remove_file(&path).unwrap();
    reload(&mut a);
    reload(&mut a);
    assert_eq!(active_text(&a), "xdisk", "there is nothing to read");
    assert!(status(&a).0.contains("not on disk"));
}

#[test]
fn programs_start_again_in_the_same_tab() {
    let (mut a, _) = with_shell("reload-shell");
    let (old, tab) = (session(&a), a.ws.active_tab().unwrap().id);
    a.term_out.clear();
    reload(&mut a);
    let new = session(&a);
    assert_ne!(old, new);
    assert_eq!(a.ws.active_tab().unwrap().id, tab);
    assert_eq!(a.term_out[0], TermRequest::Kill { id: old });
    assert!(matches!(&a.term_out[1], TermRequest::Spawn { id, .. } if *id == new));
    assert_eq!((a.terms.sessions.len(), a.terms.shell), (1, Some(new)));

    a.run(Action::AgentsFocus);
    let agent = a.fake_agent("Fake");
    reload(&mut a);
    assert_eq!(session(&a), agent, "it is working: asks first");
    reload(&mut a);
    assert_ne!(session(&a), agent);
}

#[test]
fn tools_read_their_lists_again() {
    let (mut a, _) = app("reload-tool");
    a.run(Action::DockerToggle);
    a.docker_out.clear();
    reload(&mut a);
    assert_eq!(a.docker_out, [DockerRequest::Refresh]);
}
