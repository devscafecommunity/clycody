//! The Tunnels tab: servers to work on and ports forwarded through them.
//!
//! Each tunnel is an `ssh` on a terminal of its own, without a tab. It gets
//! one only when it asks something (a password, whether to trust the
//! server), so the answer goes straight to `ssh` and the editor never keeps
//! it.

use std::collections::HashMap;
use std::path::PathBuf;

use clycody_layout::{Direction, Key, PaneId, TabContent};
use clycody_ssh::{Host, Saved, UP};
use clycody_term::TermId;

use crate::app::App;
use crate::input::KeyInput;
use crate::list::{self, ListPos};
use crate::prompt::{LineInput, Purpose};
use crate::sessions::{SessionKind, TermSession, shorten};

/// Columns of a server's name on the status bar.
const NAME_WIDTH: usize = 20;

/// Where servers and tunnels are read from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshFiles {
    /// SSH configuration.
    pub config: Option<PathBuf>,
    /// `config` is not the one `ssh` reads by itself.
    pub custom: bool,
    /// Saved servers and tunnels.
    pub saved: Option<PathBuf>,
}

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Heading.
    Title(&'static str),
    /// A saved tunnel, by index.
    Tunnel(usize),
    /// A server, by index.
    Server(usize),
}

/// How a tunnel is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Not running.
    Off,
    /// Logging in.
    Connecting,
    /// Connected.
    Up,
    /// It ended by itself: why.
    Failed(String),
}

/// A button at the top of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelButton {
    /// Ask for a server.
    AddServer,
    /// Ask for a tunnel through the selected server.
    NewTunnel,
}

/// Buttons and their labels, left to right.
pub const BUTTONS: [(TunnelButton, &str); 2] = [
    (TunnelButton::NewTunnel, " New tunnel "),
    (TunnelButton::AddServer, " Add server "),
];

/// State of the tab.
#[derive(Debug, Default)]
pub struct TunnelState {
    /// Files.
    pub files: SshFiles,
    /// Servers of the configuration and added ones.
    pub servers: Vec<Host>,
    /// Saved tunnels and servers.
    pub saved: Vec<Saved>,
    /// Rows of the list.
    pub rows: Vec<Row>,
    /// Selected row and scroll position.
    pub pos: ListPos,
    /// The last change could not be written.
    unsaved: bool,
    /// Why tunnels ended.
    failed: HashMap<Saved, String>,
}

/// `ssh` waits for an answer: a password, a code, yes or no.
fn asks(screen: &str) -> bool {
    let last = screen.lines().map(str::trim).rfind(|l| !l.is_empty());
    last.is_some_and(|l| l.ends_with([':', '?']))
}

impl TunnelState {
    fn refresh_rows(&mut self) {
        let keep = self.rows.get(self.pos.selected).copied();
        let tunnels = (0..self.saved.len()).filter(|i| self.saved[*i].forward.is_some());
        let mut rows: Vec<Row> = tunnels.map(Row::Tunnel).collect();
        if !rows.is_empty() {
            rows.insert(0, Row::Title("TUNNELS"));
        }
        rows.push(Row::Title("SERVERS"));
        rows.extend((0..self.servers.len()).map(Row::Server));
        self.rows = rows;
        let same = keep.and_then(|k| self.rows.iter().position(|r| *r == k));
        self.select(same.unwrap_or(self.pos.selected), 1);
    }

    fn select(&mut self, row: usize, by: isize) {
        let heading = |i: usize| matches!(self.rows[i], Row::Title(_));
        self.pos.select(row, by, self.rows.len(), heading);
    }

    /// Server of the selected row.
    fn server(&self) -> Option<&str> {
        match *self.rows.get(self.pos.selected)? {
            Row::Tunnel(i) => self.saved.get(i).map(|s| s.host.as_str()),
            Row::Server(i) => self.servers.get(i).map(|h| h.name.as_str()),
            Row::Title(_) => None,
        }
    }
}

impl App {
    /// Sets where servers and tunnels are read from.
    pub fn set_ssh_files(&mut self, files: SshFiles) {
        self.tunnels.files = files;
    }

    /// Opens the Tunnels tab, or goes back to the document from it.
    pub(crate) fn toggle_tunnels(&mut self) {
        if self.tab_has_keys(TabContent::Tunnels) {
            return self.leave_tool();
        }
        self.read_servers();
        self.show_tunnels();
    }

    fn show_tunnels(&mut self) {
        self.show_tab(TabContent::Tunnels);
        self.tunnels.pos.reveal();
    }

    pub(crate) fn read_servers(&mut self) {
        let t = &mut self.tunnels;
        // What could not be saved is only in memory.
        if let Some(path) = t.files.saved.as_ref().filter(|_| !t.unsaved) {
            t.saved = clycody_ssh::load(path);
        }
        // Another window may have removed one that is connected here.
        for s in &self.terms.sessions {
            if let SessionKind::Tunnel(live) = &s.kind {
                if !t.saved.contains(live) {
                    t.saved.push(live.clone());
                }
            }
        }
        let config = t.files.config.as_deref();
        t.servers = config.map(clycody_ssh::hosts).unwrap_or_default();
        for s in &t.saved {
            if !t.servers.iter().any(|h| h.name == s.host) {
                t.servers.push(Host {
                    name: s.host.clone(),
                    address: String::new(),
                });
            }
        }
        t.refresh_rows();
    }

    fn save_servers(&mut self) {
        let t = &mut self.tunnels;
        let stored = t
            .files
            .saved
            .as_ref()
            .map(|p| clycody_ssh::store(p, &t.saved));
        t.unsaved = matches!(stored, Some(Err(_)));
        if let Some(Err(e)) = stored {
            self.warn(format!("The tunnels were not saved: {e}"));
        }
        self.read_servers();
    }

    // ----- connections ----------------------------------------------------

    fn tunnel_session(&self, tunnel: &Saved) -> Option<&TermSession> {
        let mut all = self.terms.sessions.iter();
        all.find(|s| matches!(&s.kind, SessionKind::Tunnel(t) if t == tunnel))
    }

    /// How `tunnel` is doing.
    pub fn link(&self, tunnel: &Saved) -> Link {
        match self.tunnel_session(tunnel) {
            Some(s) if s.up => Link::Up,
            Some(_) => Link::Connecting,
            None => {
                let failed = self.tunnels.failed.get(tunnel).cloned();
                failed.map_or(Link::Off, Link::Failed)
            }
        }
    }

    fn ssh_args(&self, host: &str, tunnel: Option<&Saved>) -> Vec<String> {
        let files = &self.tunnels.files;
        let config = files.config.as_deref().filter(|_| files.custom);
        clycody_ssh::args(host, tunnel.and_then(|t| t.forward.as_ref()), config)
    }

    /// Connects `tunnel`, or disconnects it.
    fn toggle_tunnel(&mut self, tunnel: &Saved) {
        if let Some(id) = self.tunnel_session(tunnel).map(|s| s.id) {
            self.close_session(id);
            return self.info(format!("Disconnected from {}", tunnel.host));
        }
        self.tunnels.failed.remove(tunnel);
        let args = self.ssh_args(&tunnel.host, Some(tunnel));
        let kind = SessionKind::Tunnel(tunnel.clone());
        self.spawn(kind, tunnel.host.clone(), Some("ssh".into()), args);
    }

    /// Opens a terminal on `host`.
    fn open_remote(&mut self, host: &str) {
        let args = self.ssh_args(host, None);
        let kind = SessionKind::Remote(host.into());
        let id = self.spawn(kind, host.into(), Some("ssh".into()), args);
        self.terms.shell = Some(id);
        let content = TabContent::Session(id.0);
        self.open_tool(content, App::is_shell, Direction::Down);
    }

    /// Output of an `ssh` session, already on its screen.
    pub(crate) fn ssh_output(&mut self, id: TermId, bytes: &[u8]) {
        let Some(s) = self.session_mut(id).filter(|s| !s.up) else {
            return;
        };
        // The mark may come in two pieces.
        s.tail.extend_from_slice(bytes);
        if s.tail.windows(UP.len()).any(|w| w == UP) {
            s.up = true;
            s.tail = Vec::new();
            return self.ssh_up(id);
        }
        let extra = s.tail.len().saturating_sub(UP.len());
        s.tail.drain(..extra);
        let tunnel = matches!(s.kind, SessionKind::Tunnel(_));
        let content = TabContent::Session(id.0);
        if tunnel && asks(&s.emu.contents()) && !self.ws.tabs().any(|(_, t)| t.content == content) {
            self.open_tool(content, |_, c| c == TabContent::Tunnels, Direction::Down);
        }
    }

    fn ssh_up(&mut self, id: TermId) {
        let Some(SessionKind::Tunnel(t)) = self.session(id).map(|s| s.kind.clone()) else {
            return;
        };
        self.drop_question(id);
        let what = t.forward.as_ref().map(|f| f.describe());
        let what = what.unwrap_or_default();
        self.info(format!("Connected to {}: {what}", t.host));
    }

    /// Closes the tab a tunnel asked its question in.
    fn drop_question(&mut self, id: TermId) {
        let content = TabContent::Session(id.0);
        let at = self.ws.tabs().find(|(_, t)| t.content == content);
        let Some((pane, tab)) = at.map(|(p, t)| (p, t.id)) else {
            return;
        };
        let had_keys = self.ws.active_tab().is_some_and(|t| t.id == tab);
        self.ws.close(pane, tab);
        if had_keys {
            self.show_tunnels();
        }
    }

    /// An `ssh` ended by itself. A terminal stays to be read, a tunnel goes.
    pub(crate) fn ssh_ended(&mut self, id: TermId) {
        let Some(s) = self.session(id) else {
            return;
        };
        let SessionKind::Tunnel(tunnel) = s.kind.clone() else {
            return;
        };
        let screen = s.emu.contents();
        let mut lines = screen.lines().map(str::trim);
        // For a port in use the last line only says that it did not work.
        let bind = lines.clone().find(|l| l.starts_with("bind "));
        let said = bind.or_else(|| lines.rfind(|l| !l.is_empty()));
        let why = said
            .or(s.exited.as_deref())
            .unwrap_or("it ended")
            .to_string();
        let lost = if s.up { "Lost" } else { "Could not connect" };
        self.drop_question(id);
        self.close_session(id);
        self.warn(format!("{lost}: {} ({why})", tunnel.host));
        self.tunnels.failed.insert(tunnel, why);
    }

    /// Label of the status-bar button: where the editor is connected to.
    pub(crate) fn tunnels_label(&self) -> Option<String> {
        let name = |s: &TermSession| {
            let (host, port) = match &s.kind {
                _ if s.exited.is_some() => return None,
                SessionKind::Remote(h) => (h, String::new()),
                SessionKind::Tunnel(t) => {
                    let port = t.forward.as_ref().map(|f| format!(" {}", f.short()));
                    (&t.host, port.unwrap_or_default())
                }
                _ => return None,
            };
            let wait = if s.up { "" } else { "…" };
            Some(format!("{}{port}{wait}", shorten(host, NAME_WIDTH)))
        };
        let all: Vec<String> = self.terms.sessions.iter().filter_map(name).collect();
        let more = match all.len() {
            0 | 1 => String::new(),
            n => format!(" +{}", n - 1),
        };
        // The newest: what was just asked for.
        all.last().map(|last| format!(" ⇄ {last}{more} "))
    }

    // ----- commands -------------------------------------------------------

    fn ask_server(&mut self) {
        self.open_prompt(
            Purpose::AddServer,
            " Add a server ".into(),
            Some(LineInput::default()),
            "user@host or user@host:port",
        );
    }

    fn ask_tunnel(&mut self) {
        let Some(host) = self.tunnels.server().map(str::to_string) else {
            return self.ask_server();
        };
        self.open_prompt(
            Purpose::AddTunnel(host.clone()),
            format!(" New tunnel through {host} "),
            Some(LineInput::default()),
            "5432 · 8080:db:5432 · socks 1080 · remote 9000:3000",
        );
    }

    /// Adds the server typed.
    pub(crate) fn add_server(&mut self, text: &str) -> Result<(), String> {
        let host = clycody_ssh::parse_host(text)?;
        if !self.tunnels.servers.iter().any(|h| h.name == host) {
            self.tunnels.saved.push(Saved {
                host: host.clone(),
                forward: None,
            });
            self.save_servers();
        }
        let t = &mut self.tunnels;
        let is_it = |r: &Row| matches!(r, Row::Server(i) if t.servers[*i].name == host);
        if let Some(row) = t.rows.iter().position(is_it) {
            t.select(row, 1);
        }
        Ok(())
    }

    /// Adds the tunnel typed and connects it.
    pub(crate) fn add_tunnel(&mut self, host: &str, text: &str) -> Result<(), String> {
        let tunnel = Saved {
            host: host.into(),
            forward: Some(text.parse()?),
        };
        if !self.tunnels.saved.contains(&tunnel) {
            self.tunnels.saved.push(tunnel.clone());
            self.save_servers();
        }
        let t = &mut self.tunnels;
        let is_it = |r: &Row| matches!(r, Row::Tunnel(i) if t.saved[*i] == tunnel);
        if let Some(row) = t.rows.iter().position(is_it) {
            t.select(row, 1);
        }
        if self.tunnel_session(&tunnel).is_none() {
            self.toggle_tunnel(&tunnel);
        }
        Ok(())
    }

    /// Forgets the selected tunnel or added server.
    fn forget_tunnel(&mut self) {
        let t = &self.tunnels;
        let gone = match t.rows.get(t.pos.selected) {
            Some(Row::Tunnel(i)) => t.saved[*i].clone(),
            Some(Row::Server(i)) => Saved {
                host: t.servers[*i].name.clone(),
                forward: None,
            },
            _ => return,
        };
        if gone.forward.is_none() {
            if !t.saved.contains(&gone) {
                return self.info("This server is in your SSH configuration, or has tunnels");
            }
        } else if let Some(id) = self.tunnel_session(&gone).map(|s| s.id) {
            self.close_session(id);
        }
        self.tunnels.failed.remove(&gone);
        self.tunnels.saved.retain(|s| *s != gone);
        self.save_servers();
    }

    fn tunnels_enter(&mut self) {
        let t = &self.tunnels;
        match t.rows.get(t.pos.selected) {
            Some(Row::Tunnel(i)) => {
                let tunnel = t.saved[*i].clone();
                self.toggle_tunnel(&tunnel);
            }
            Some(Row::Server(_)) => self.tunnels_terminal(),
            _ => self.ask_server(),
        }
    }

    fn tunnels_terminal(&mut self) {
        if let Some(host) = self.tunnels.server().map(str::to_string) {
            self.open_remote(&host);
        }
    }

    // ----- input ----------------------------------------------------------

    /// A key in the tab that no shortcut took.
    pub(crate) fn tunnels_key(&mut self, key: KeyInput) {
        let t = &mut self.tunnels;
        match key.chord.key {
            Key::Up => t.select(t.pos.selected.saturating_sub(1), -1),
            Key::Down => t.select(t.pos.selected + 1, 1),
            Key::Home => t.select(0, 1),
            Key::End => t.select(usize::MAX, -1),
            Key::Enter => self.tunnels_enter(),
            Key::Delete | Key::Char('x') => self.forget_tunnel(),
            Key::Char('n') => self.ask_tunnel(),
            Key::Char('a') => self.ask_server(),
            Key::Char('t') => self.tunnels_terminal(),
            Key::Esc => self.leave_tool(),
            _ => {}
        }
    }

    /// A left click in the tab in `pane`.
    pub(crate) fn tunnels_click(&mut self, pane: PaneId, col: u16, row: u16) {
        let l = list::layout(self.body_of(pane));
        let button = list::buttons(l.top, &BUTTONS)
            .into_iter()
            .find(|b| b.1.contains(col, row));
        match button.map(|b| b.0) {
            Some(TunnelButton::AddServer) => return self.ask_server(),
            Some(TunnelButton::NewTunnel) => return self.ask_tunnel(),
            None => {}
        }
        let i = self.tunnels.pos.scroll + row.saturating_sub(l.list.y) as usize;
        let on_row = !matches!(self.tunnels.rows.get(i), None | Some(Row::Title(_)));
        if !l.list.contains(col, row) || !on_row {
            return;
        }
        let clicks = self.click_count(col, row);
        self.tunnels.select(i, 1);
        if clicks == 2 {
            self.tunnels_enter();
        }
    }

    /// Clamps the scroll position.
    pub(crate) fn prepare_tunnels(&mut self) {
        if let Some(pane) = self.pane_showing(TabContent::Tunnels) {
            let page = list::layout(self.body_of(pane)).list.h as usize;
            let t = &mut self.tunnels;
            t.pos.place(t.rows.len(), page);
        }
    }
}
