//! The Tunnels tab, end to end, with what `ssh` says made up.

use std::fs;
use std::path::PathBuf;

use clycody_layout::{Action, TabContent};
use clycody_ssh::UP;
use clycody_term::{TermEvent, TermId};

use crate::app::App;
use crate::app_tests::{app, key, screen, status, typ};
use crate::sessions::{StatusItem, TermRequest};
use crate::tunnels::{Link, SshFiles};

fn open(tag: &str) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    fs::write(d.join("ssh"), "Host prod\n HostName 10.0.0.1\nHost lab\n").unwrap();
    a.set_ssh_files(SshFiles {
        config: Some(d.join("ssh")),
        custom: false,
        saved: Some(d.join("conf/tunnels")),
    });
    a.run(Action::TunnelsToggle);
    (a, d)
}

/// The `ssh` started last.
fn spawned(a: &mut App) -> (TermId, Vec<String>) {
    let all = std::mem::take(&mut a.term_out);
    let found = all.into_iter().rev().find_map(|r| match r {
        TermRequest::Spawn { id, spec } => Some((id, spec)),
        _ => None,
    });
    let (id, spec) = found.expect("something was started");
    assert_eq!(spec.command.as_deref(), Some("ssh"));
    (id, spec.args)
}

fn says(a: &mut App, id: TermId, bytes: &[u8]) {
    let bytes = bytes.to_vec();
    a.term_event(TermEvent::Output { id, bytes });
}

fn ends(a: &mut App, id: TermId) {
    a.term_event(TermEvent::Exited {
        id,
        code: Some(255),
        error: None,
    });
}

fn bar(a: &App) -> Option<String> {
    let all = a.status_items().into_iter();
    all.filter(|i| i.0 == StatusItem::Tunnels)
        .map(|i| i.1)
        .next()
}

fn active(a: &App) -> TabContent {
    a.ws.active_tab().unwrap().content
}

fn new_tunnel(a: &mut App, what: &str) {
    key(a, "n");
    typ(a, what);
    key(a, "enter");
}

#[test]
fn a_tunnel_from_start_to_end() {
    let (mut a, d) = open("tun-life");
    let shown = screen(&mut a).concat();
    assert!(shown.contains("prod") && shown.contains("10.0.0.1") && shown.contains("lab"));
    assert_eq!(bar(&a), None);
    new_tunnel(&mut a, "8080:db:5432");
    let (id, args) = spawned(&mut a);
    assert!(args.contains(&"127.0.0.1:8080:db:5432".into()) && args.last().unwrap() == "prod");
    assert_eq!(bar(&a).unwrap(), " ⇄ prod :8080… ");
    // The mark in two pieces.
    says(&mut a, id, &UP[..4]);
    assert!(bar(&a).unwrap().contains('…'));
    says(&mut a, id, &UP[4..]);
    assert_eq!(bar(&a).unwrap(), " ⇄ prod :8080 ");
    assert!(screen(&mut a).concat().contains("connected"));
    assert_eq!(active(&a), TabContent::Tunnels);
    let saved = fs::read_to_string(d.join("conf/tunnels")).unwrap();
    assert!(saved.contains("prod 8080:db:5432"));

    key(&mut a, "enter");
    assert!(a.term_out.contains(&TermRequest::Kill { id }));
    assert_eq!(bar(&a), None);
    key(&mut a, "x");
    assert!(a.tunnels.saved.is_empty());
}

#[test]
fn questions_get_a_tab_until_they_are_answered() {
    let (mut a, _) = open("tun-ask");
    new_tunnel(&mut a, "80");
    let (id, _) = spawned(&mut a);
    says(&mut a, id, b"Warning: something\r\n");
    assert_eq!(active(&a), TabContent::Tunnels);
    says(&mut a, id, b"me@prod's password: ");
    assert_eq!(active(&a), TabContent::Session(id.0));
    a.term_out.clear();
    typ(&mut a, "s");
    let sent = TermRequest::Input {
        id,
        bytes: b"s".to_vec(),
    };
    assert!(a.term_out.contains(&sent), "straight to ssh");
    says(&mut a, id, UP);
    assert_eq!(active(&a), TabContent::Tunnels);
    assert!(
        !a.ws
            .tabs()
            .any(|(_, t)| t.content == TabContent::Session(id.0))
    );
    assert!(a.terms.sessions.iter().any(|s| s.id == id), "still running");
}

#[test]
fn failures_and_lost_connections_say_why() {
    let (mut a, _) = open("tun-fail");
    new_tunnel(&mut a, "80");
    let (id, _) = spawned(&mut a);
    says(
        &mut a,
        id,
        b"bind [127.0.0.1]:80: Address already in use\r\nCould not request\r\n",
    );
    ends(&mut a, id);
    assert!(status(&a).0.starts_with("Could not connect: prod (bind"));
    let tunnel = a.tunnels.saved[0].clone();
    assert!(matches!(a.link(&tunnel), Link::Failed(w) if w.contains("in use")));
    assert_eq!(bar(&a), None);
    key(&mut a, "enter");
    let (id, _) = spawned(&mut a);
    says(&mut a, id, UP);
    ends(&mut a, id);
    assert!(status(&a).0.starts_with("Lost: prod"));
}

#[test]
fn a_terminal_on_a_server() {
    let (mut a, _) = open("tun-shell");
    key(&mut a, "down");
    key(&mut a, "enter");
    let (id, args) = spawned(&mut a);
    assert!(!args.contains(&"-N".into()) && args.last().unwrap() == "lab");
    assert_eq!(active(&a), TabContent::Session(id.0));
    says(&mut a, id, UP);
    assert_eq!(bar(&a).unwrap(), " ⇄ lab ");
    let count = |a: &App, item| {
        let all = a.status_items();
        all.into_iter().find(|i| i.0 == item).unwrap().1
    };
    assert!(!count(&a, StatusItem::Agents).contains('1'), "no agent");
    ends(&mut a, id);
    assert_eq!(bar(&a), None);
    assert_eq!(active(&a), TabContent::Session(id.0), "left to be read");
}

#[test]
fn servers_are_added_and_checked() {
    let (mut a, _) = open("tun-add");
    key(&mut a, "a");
    typ(&mut a, "-oProxyCommand=x");
    key(&mut a, "enter");
    assert!(a.prompt.as_ref().unwrap().failed);
    key(&mut a, "esc");
    key(&mut a, "a");
    typ(&mut a, "me@box:2222");
    key(&mut a, "enter");
    assert!(screen(&mut a).concat().contains("me@box:2222"));
    new_tunnel(&mut a, "nonsense");
    assert!(a.prompt.as_ref().unwrap().failed);
    key(&mut a, "esc");
    // Those of the SSH configuration are not ours to remove.
    key(&mut a, "x");
    assert_eq!(a.tunnels.servers.len(), 2);
    key(&mut a, "home");
    key(&mut a, "x");
    assert_eq!(a.tunnels.servers.len(), 2);
}

#[test]
fn tunnels_that_cannot_be_saved_stay_in_the_list() {
    let (mut a, d) = open("tun-readonly");
    fs::write(d.join("conf"), "a file where the folder should be").unwrap();
    new_tunnel(&mut a, "80");
    let (id, _) = spawned(&mut a);
    says(&mut a, id, UP);
    for _ in 0..2 {
        a.run(Action::TunnelsToggle);
    }
    let tunnel = a.tunnels.saved[0].clone();
    assert_eq!(a.link(&tunnel), Link::Up);
    key(&mut a, "home");
    key(&mut a, "enter");
    assert!(a.term_out.contains(&TermRequest::Kill { id }));
}
