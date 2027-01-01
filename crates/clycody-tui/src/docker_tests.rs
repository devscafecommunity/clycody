//! The Docker tab, end to end, with made-up containers.

use std::fs;
use std::time::{Duration, Instant};

use clycody_docker::{Container, Image, Snapshot, Verb};
use clycody_layout::{Action, TabContent};

use crate::app::App;
use crate::app_tests::{app, key, screen, status};
use crate::docker_ui::{DockerEvent, DockerRequest, Row};
use crate::sessions::TermRequest;

fn container(name: &str, project: &str, running: bool) -> Container {
    Container {
        id: format!("id-{name}"),
        name: name.into(),
        image: "img".into(),
        running,
        status: if running { "Up 1 hour" } else { "Exited (0)" }.into(),
        ports: String::new(),
        project: project.into(),
    }
}

fn some() -> Snapshot {
    Snapshot {
        containers: vec![
            container("web-db", "web", true),
            container("web-php", "web", false),
            container("solo", "", false),
        ],
        images: vec![Image {
            id: "1".into(),
            name: "php:8".into(),
            size: "5MB".into(),
        }],
        volumes: vec!["data".into()],
    }
}

fn open(tag: &str) -> App {
    let (mut a, _) = app(tag);
    a.run(Action::DockerToggle);
    assert_eq!(a.docker_out, [DockerRequest::Refresh]);
    a.docker_out.clear();
    a.docker_event(DockerEvent::Snapshot(Ok(some())));
    a
}

fn select(a: &mut App, row: &Row) {
    key(a, "home");
    while a.docker.rows[a.docker.pos.selected] != *row {
        let before = a.docker.pos.selected;
        key(a, "down");
        assert_ne!(a.docker.pos.selected, before, "{row:?} not found");
    }
}

fn act(verb: Verb, ids: &[&str]) -> DockerRequest {
    DockerRequest::Act(verb, ids.iter().map(ToString::to_string).collect())
}

#[test]
fn start_stop_by_container_and_by_project() {
    let mut a = open("dock-act");
    let shown = screen(&mut a).concat();
    for text in ["CONTAINERS 3", "web-db", "Up 1 hour", "php:8", "VOLUMES 1"] {
        assert!(shown.contains(text), "{text}");
    }
    // Something in the project runs: that is stopped.
    select(&mut a, &Row::Project("web".into()));
    key(&mut a, "s");
    assert_eq!(a.docker_out, [act(Verb::Stop, &["id-web-db"])]);
    assert!(screen(&mut a).concat().contains("stopping…"));
    key(&mut a, "s");
    assert_eq!(a.docker_out.len(), 1, "once is enough");
    a.docker_out.clear();
    let ids = vec!["id-web-db".to_string()];
    a.docker_event(DockerEvent::Done(Verb::Stop, ids, Err("no".into())));
    assert_eq!(status(&a), ("Docker: no".into(), true));
    assert_eq!(a.docker_out, [DockerRequest::Refresh]);
    a.docker_out.clear();
    select(&mut a, &Row::Container(2));
    key(&mut a, "s");
    assert_eq!(a.docker_out, [act(Verb::Start, &["id-solo"])]);
}

#[test]
fn removing_asks_first() {
    let mut a = open("dock-rm");
    select(&mut a, &Row::Container(0));
    key(&mut a, "x");
    assert!(a.prompt.is_none() && status(&a).0.contains("running"));
    select(&mut a, &Row::Volume(0));
    key(&mut a, "x");
    assert!(a.prompt.as_ref().unwrap().title.contains("ALL ITS DATA"));
    key(&mut a, "esc");
    assert!(a.docker_out.is_empty());
    key(&mut a, "x");
    key(&mut a, "enter");
    assert_eq!(a.docker_out, [act(Verb::RemoveVolume, &["data"])]);
}

#[test]
fn logs_shell_and_compose_open_terminals() {
    let mut a = open("dock-term");
    let spawned = |a: &mut App| {
        let all = std::mem::take(&mut a.term_out);
        all.into_iter().find_map(|r| match r {
            TermRequest::Spawn { spec, .. } => Some(spec.args.join(" ")),
            _ => None,
        })
    };
    select(&mut a, &Row::Container(2));
    key(&mut a, "t");
    assert_eq!(spawned(&mut a), None, "not running");
    key(&mut a, "u");
    assert_eq!(spawned(&mut a), None, "no Compose file");
    key(&mut a, "enter");
    assert_eq!(spawned(&mut a).unwrap(), "logs -f --tail 500 id-solo");
    assert!(matches!(
        a.ws.active_tab().unwrap().content,
        TabContent::Session(_)
    ));
    a.run(Action::DockerToggle);
    fs::write(a.root.join("compose.yml"), "").unwrap();
    key(&mut a, "u");
    assert_eq!(spawned(&mut a).unwrap(), "compose up -d");
}

#[test]
fn the_list_is_read_while_it_is_on_screen_only() {
    let mut a = open("dock-poll");
    select(&mut a, &Row::Container(2));
    let later = Instant::now() + Duration::from_secs(4);
    a.tick(later);
    assert_eq!(a.docker_out, [DockerRequest::Refresh]);
    a.tick(later);
    assert_eq!(a.docker_out.len(), 1, "one at a time");
    // The selection follows its container.
    let mut less = some();
    less.containers.remove(0);
    a.docker_event(DockerEvent::Snapshot(Ok(less)));
    assert_eq!(a.docker.rows[a.docker.pos.selected], Row::Container(1));
    a.docker_out.clear();
    a.docker_event(DockerEvent::Snapshot(Err("Cannot connect".into())));
    assert!(screen(&mut a).concat().contains("Cannot connect"));
    key(&mut a, "esc");
    a.run(Action::TabClose);
    let tab = a.ws.tabs().find(|(_, t)| t.content == TabContent::Docker);
    if let Some((pane, tab)) = tab.map(|(p, t)| (p, t.id)) {
        a.close_tab(pane, tab);
    }
    assert!(a.docker_deadline().is_none());
}

#[test]
fn splitting_does_not_make_a_second_one() {
    let mut a = open("dock-split");
    a.run(Action::SplitVertical);
    let all = a.ws.tabs().filter(|(_, t)| t.content == TabContent::Docker);
    assert_eq!(all.count(), 1);
}
