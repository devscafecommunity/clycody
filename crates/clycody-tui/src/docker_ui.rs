//! The Docker tab: containers by Compose project, images and volumes.
//!
//! The app queues [`DockerRequest`]s in `docker_out`; the UI loop runs each
//! on a thread of its own, so a container that takes long to stop does not
//! hold up the list.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use clycody_docker::{Container, Snapshot, Verb};
use clycody_layout::{Direction, Key, PaneId, TabContent};

use crate::app::App;
use crate::input::KeyInput;
use crate::list::{self, ListPos};
use crate::prompt::Purpose;
use crate::sessions::SessionKind;

/// How often the list is read while it is on screen.
const POLL: Duration = Duration::from_secs(3);
/// Files that describe a Compose project.
const COMPOSE: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// Work for the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerRequest {
    /// Read everything.
    Refresh,
    /// Do this to these ids.
    Act(Verb, Vec<String>),
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerEvent {
    /// What there is.
    Snapshot(Result<Snapshot, String>),
    /// Something was done, or not.
    Done(Verb, Vec<String>, Result<(), String>),
}

/// Runs `req`.
pub fn run(req: DockerRequest) -> DockerEvent {
    match req {
        DockerRequest::Refresh => DockerEvent::Snapshot(clycody_docker::snapshot()),
        DockerRequest::Act(verb, ids) => {
            let result = clycody_docker::act(verb, &ids);
            DockerEvent::Done(verb, ids, result)
        }
    }
}

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Heading and how many there are.
    Title(&'static str, usize),
    /// A Compose project.
    Project(String),
    /// A container, by index.
    Container(usize),
    /// An image, by index.
    Image(usize),
    /// A volume, by index.
    Volume(usize),
}

/// A button at the top of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerButton {
    /// Start or stop.
    StartStop,
    /// Follow the log.
    Logs,
    /// Open a shell.
    Shell,
}

/// Buttons and their labels, left to right.
pub const BUTTONS: [(DockerButton, &str); 3] = [
    (DockerButton::StartStop, " Start/Stop "),
    (DockerButton::Logs, " Logs "),
    (DockerButton::Shell, " Shell "),
];

/// State of the tab.
#[derive(Debug, Default)]
pub struct DockerState {
    /// What there is.
    pub all: Snapshot,
    /// The first answer arrived.
    pub loaded: bool,
    /// Why it could not be read.
    pub error: Option<String>,
    /// Rows of the list.
    pub rows: Vec<Row>,
    /// Selected row and scroll position.
    pub pos: ListPos,
    /// What is being done to each id.
    pub busy: HashMap<String, Verb>,
    asked: Option<Instant>,
    waiting: bool,
}

impl DockerState {
    /// What stays the same about a row when the list changes.
    fn key(&self, row: &Row) -> String {
        match row {
            Row::Title(t, _) => format!("t{t}"),
            Row::Project(p) => format!("p{p}"),
            Row::Container(i) => format!("c{}", self.all.containers[*i].id),
            Row::Image(i) => format!("i{}", self.all.images[*i].name),
            Row::Volume(i) => format!("v{}", self.all.volumes[*i]),
        }
    }

    fn set(&mut self, all: Snapshot) {
        let keep = self.rows.get(self.pos.selected).map(|r| self.key(r));
        self.all = all;
        let mut rows = vec![Row::Title("CONTAINERS", self.all.containers.len())];
        let mut project = "";
        for (i, c) in self.all.containers.iter().enumerate() {
            if c.project != project {
                project = &c.project;
                if !project.is_empty() {
                    rows.push(Row::Project(project.into()));
                }
            }
            rows.push(Row::Container(i));
        }
        rows.push(Row::Title("IMAGES", self.all.images.len()));
        rows.extend((0..self.all.images.len()).map(Row::Image));
        rows.push(Row::Title("VOLUMES", self.all.volumes.len()));
        rows.extend((0..self.all.volumes.len()).map(Row::Volume));
        self.rows = rows;
        let same = keep.and_then(|k| self.rows.iter().position(|r| self.key(r) == k));
        let at = same.unwrap_or(self.pos.selected);
        if at != self.pos.selected || same.is_none() {
            self.select(at, 1);
        }
    }

    fn select(&mut self, row: usize, by: isize) {
        let heading = |i: usize| matches!(self.rows[i], Row::Title(..));
        self.pos.select(row, by, self.rows.len(), heading);
    }

    /// Containers of the selected row: one, or those of a project.
    fn containers(&self) -> Vec<&Container> {
        let all = &self.all.containers;
        match self.rows.get(self.pos.selected) {
            Some(Row::Container(i)) => all.get(*i).into_iter().collect(),
            Some(Row::Project(p)) => all.iter().filter(|c| c.project == *p).collect(),
            _ => Vec::new(),
        }
    }

    /// The container of the selected row, for what is done to one only.
    fn container(&self) -> Result<&Container, &'static str> {
        match self.rows.get(self.pos.selected) {
            Some(Row::Container(i)) => self.all.containers.get(*i).ok_or("It is gone"),
            _ => Err("Select a container"),
        }
    }
}

impl App {
    /// Opens the Docker tab, or goes back to the document from it.
    pub(crate) fn toggle_docker(&mut self) {
        if self.tab_has_keys(TabContent::Docker) {
            return self.leave_tool();
        }
        self.show_tab(TabContent::Docker);
        self.docker.pos.reveal();
        self.docker_refresh();
    }

    pub(crate) fn docker_refresh(&mut self) {
        self.docker.asked = Some(Instant::now());
        self.docker.waiting = true;
        self.docker_out.push(DockerRequest::Refresh);
    }

    /// When the list on screen is read again.
    pub(crate) fn docker_deadline(&self) -> Option<Instant> {
        let d = &self.docker;
        let shown = self.pane_showing(TabContent::Docker).is_some();
        d.asked.filter(|_| shown && !d.waiting).map(|t| t + POLL)
    }

    /// Reads the list again if it is time.
    pub(crate) fn docker_tick(&mut self, now: Instant) {
        if self.docker_deadline().is_some_and(|t| t <= now) {
            self.docker_refresh();
        }
    }

    /// Applies an answer.
    pub fn docker_event(&mut self, ev: DockerEvent) {
        match ev {
            DockerEvent::Snapshot(result) => {
                let d = &mut self.docker;
                d.waiting = false;
                d.loaded = true;
                match result {
                    Ok(all) => {
                        d.error = None;
                        d.set(all);
                    }
                    Err(e) => {
                        d.set(Snapshot::default());
                        d.error = Some(e);
                    }
                }
            }
            DockerEvent::Done(_, ids, result) => {
                for id in &ids {
                    self.docker.busy.remove(id);
                }
                if let Err(e) = result {
                    self.warn(format!("Docker: {e}"));
                }
                self.docker_refresh();
            }
        }
    }

    // ----- commands -------------------------------------------------------

    /// Does `verb` to `ids`.
    pub(crate) fn docker_act(&mut self, verb: Verb, ids: Vec<String>) {
        if ids.is_empty() {
            return self.info("Select a container or a project");
        }
        if ids.iter().any(|id| self.docker.busy.contains_key(id)) {
            return self.info("Wait for it to finish");
        }
        for id in &ids {
            self.docker.busy.insert(id.clone(), verb);
        }
        self.docker_out.push(DockerRequest::Act(verb, ids));
    }

    /// Stops what runs in the selected row, or starts it if nothing does.
    fn docker_start_stop(&mut self) {
        let all = self.docker.containers();
        let ids = |running: bool| -> Vec<String> {
            let some = all.iter().filter(|c| c.running == running);
            some.map(|c| c.id.clone()).collect()
        };
        let (on, off) = (ids(true), ids(false));
        match on.is_empty() {
            true => self.docker_act(Verb::Start, off),
            false => self.docker_act(Verb::Stop, on),
        }
    }

    fn docker_restart(&mut self) {
        let ids = self
            .docker
            .containers()
            .iter()
            .map(|c| c.id.clone())
            .collect();
        self.docker_act(Verb::Restart, ids);
    }

    /// Asks before removing what is selected.
    fn docker_remove(&mut self) {
        let d = &self.docker;
        let (verb, ids, what) = match d.rows.get(d.pos.selected) {
            Some(Row::Image(i)) => {
                let image = &d.all.images[*i];
                // By name: an id may have other names too.
                let (id, name) = (image.name.clone(), &image.name);
                (Verb::RemoveImage, vec![id], format!("image {name}"))
            }
            Some(Row::Volume(i)) => {
                let name = &d.all.volumes[*i];
                let what = format!("volume {name} and ALL ITS DATA");
                (Verb::RemoveVolume, vec![name.clone()], what)
            }
            Some(Row::Container(i)) => {
                let c = &d.all.containers[*i];
                if c.running {
                    return self.info("It is running: S stops it");
                }
                let what = format!("container {}", c.name);
                (Verb::Remove, vec![c.id.clone()], what)
            }
            _ => return self.info("Select a container, an image or a volume"),
        };
        self.open_prompt(
            Purpose::DockerRemove(verb, ids),
            format!(" Remove {what}? "),
            None,
            "Enter: yes · Esc: no",
        );
    }

    /// Runs `docker args` in a terminal tab.
    fn docker_terminal(&mut self, label: String, args: Vec<String>) {
        let id = self.spawn(SessionKind::Docker, label, Some("docker".into()), args);
        self.terms.shell = Some(id);
        let content = TabContent::Session(id.0);
        self.open_tool(content, App::is_shell, Direction::Down);
    }

    fn docker_logs(&mut self) {
        match self.docker.container() {
            Ok(c) => {
                let (label, args) = (format!("log {}", c.name), clycody_docker::logs_args(&c.id));
                self.docker_terminal(label, args);
            }
            Err(e) => self.info(e),
        }
    }

    fn docker_shell(&mut self) {
        match self.docker.container() {
            Ok(c) if !c.running => self.info("It is not running: S starts it"),
            Ok(c) => {
                let (label, args) = (c.name.clone(), clycody_docker::shell_args(&c.id));
                self.docker_terminal(label, args);
            }
            Err(e) => self.info(e),
        }
    }

    /// `docker compose up` for the open folder.
    fn docker_compose_up(&mut self) {
        if !COMPOSE.iter().any(|f| self.root.join(f).is_file()) {
            return self.info("No Compose file in this folder");
        }
        let args = ["compose", "up", "-d"].map(String::from).into();
        self.docker_terminal("compose up".into(), args);
    }

    // ----- input ----------------------------------------------------------

    /// A key in the tab that no shortcut took.
    pub(crate) fn docker_key(&mut self, key: KeyInput) {
        let d = &mut self.docker;
        match key.chord.key {
            Key::Up => d.select(d.pos.selected.saturating_sub(1), -1),
            Key::Down => d.select(d.pos.selected + 1, 1),
            Key::Home => d.select(0, 1),
            Key::End => d.select(usize::MAX, -1),
            Key::PageUp => d.select(d.pos.selected.saturating_sub(10), -1),
            Key::PageDown => d.select(d.pos.selected + 10, 1),
            Key::Enter | Key::Char('l') => self.docker_logs(),
            Key::Char('s') => self.docker_start_stop(),
            Key::Char('r') => self.docker_restart(),
            Key::Char('t') => self.docker_shell(),
            Key::Char('u') => self.docker_compose_up(),
            Key::Delete | Key::Char('x') => self.docker_remove(),
            Key::Esc => self.leave_tool(),
            _ => {}
        }
    }

    /// A left click in the tab in `pane`.
    pub(crate) fn docker_click(&mut self, pane: PaneId, col: u16, row: u16) {
        let l = list::layout(self.body_of(pane));
        let mut buttons = list::buttons(l.top, &BUTTONS).into_iter();
        match buttons.find(|b| b.1.contains(col, row)).map(|b| b.0) {
            Some(DockerButton::StartStop) => return self.docker_start_stop(),
            Some(DockerButton::Logs) => return self.docker_logs(),
            Some(DockerButton::Shell) => return self.docker_shell(),
            None => {}
        }
        let i = self.docker.pos.scroll + row.saturating_sub(l.list.y) as usize;
        let on_row = !matches!(self.docker.rows.get(i), None | Some(Row::Title(..)));
        if !l.list.contains(col, row) || !on_row {
            return;
        }
        let clicks = self.click_count(col, row);
        self.docker.select(i, 1);
        if clicks == 2 {
            self.docker_logs();
        }
    }

    /// Clamps the scroll position.
    pub(crate) fn prepare_docker(&mut self) {
        if let Some(pane) = self.pane_showing(TabContent::Docker) {
            let page = list::layout(self.body_of(pane)).list.h as usize;
            let d = &mut self.docker;
            d.pos.place(d.rows.len(), page);
        }
    }
}
