//! Terminal and agent sessions, each in a tab like any other, and the quick
//! buttons on the status bar.
//!
//! The app never touches a process: it queues [`TermRequest`]s in
//! `term_out` for the UI loop, which owns the `PtyManager`, and gets output
//! back through [`App::term_event`]. The emulators (screen state) live here,
//! so everything but the process itself is testable.

use clycody_agent::driver::{AgentProfile, Transport};
use clycody_layout::{Action, Chord, Direction, Key, PaneId, Rect, Scope, TabContent, TabId};
use clycody_ssh::Saved;
use clycody_term::{Emulator, MouseButton, MouseEvent, SpawnSpec, TermEvent, TermId, find_program};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::nav::Panel;

/// Lines of history kept per session.
const SCROLLBACK: usize = 5000;
/// Lines the wheel scrolls.
const WHEEL_LINES: isize = 3;
/// Columns of a session's title on its tab.
const TITLE_WIDTH: usize = 24;
/// Screens narrower than this name the status-bar buttons by icon only.
const FULL_LABELS: u16 = 110;
/// First launcher row, below the heading.
const LAUNCHER_TOP: u16 = 2;
/// A pane smaller than this is not split to make room for a terminal (rows)
/// or an agent (columns).
const SPLIT_MIN: (u16, u16) = (16, 110);

/// Work for the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermRequest {
    /// Start a session.
    Spawn {
        /// Session.
        id: TermId,
        /// What to run.
        spec: SpawnSpec,
    },
    /// Send bytes to a session.
    Input {
        /// Session.
        id: TermId,
        /// Bytes.
        bytes: Vec<u8>,
    },
    /// The tab changed size.
    Resize {
        /// Session.
        id: TermId,
        /// Rows.
        rows: u16,
        /// Columns.
        cols: u16,
    },
    /// End (or forget) a session.
    Kill {
        /// Session.
        id: TermId,
    },
}

/// What a session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionKind {
    /// A shell.
    Shell,
    /// An agent CLI (profile name).
    Agent(String),
    /// A shell on this server.
    Remote(String),
    /// The log of a container, or a shell in it.
    Docker,
    /// A block of code of a document.
    Code,
    /// A tunnel. It has a tab only while it asks for something.
    Tunnel(Saved),
}

impl SessionKind {
    /// A terminal to work in, here or on a server.
    fn is_shell(&self) -> bool {
        matches!(
            self,
            Self::Shell | Self::Remote(_) | Self::Docker | Self::Code
        )
    }

    fn is_agent(&self) -> bool {
        matches!(self, Self::Agent(_))
    }
}

/// One running (or finished) program.
#[derive(Debug)]
pub struct TermSession {
    /// Id.
    pub id: TermId,
    /// Terminal or agent.
    pub kind: SessionKind,
    /// Name on its tab.
    pub label: String,
    /// Program and arguments, to start it again; no program is the shell.
    pub(crate) run: (Option<String>, Vec<String>),
    /// Screen.
    pub emu: Emulator,
    /// Why it ended, once it has.
    pub exited: Option<String>,
    /// `ssh` is connected.
    pub up: bool,
    /// Last bytes of an `ssh` that is not connected yet.
    pub(crate) tail: Vec<u8>,
    /// Selected cells: anchor and head `(row, col)` on the visible screen.
    pub sel: Option<((u16, u16), (u16, u16))>,
}

/// A quick button on the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusItem {
    /// Connected servers and tunnels; absent without any.
    Tunnels,
    /// Problems panel (shows the error and warning counts).
    Problems,
    /// Terminals.
    Terminal,
    /// Agents.
    Agents,
    /// Git changes (shows the branch).
    Git,
}

/// All sessions.
#[derive(Debug, Default)]
pub struct Terminals {
    /// Sessions, in creation order.
    pub sessions: Vec<TermSession>,
    /// Shell used last.
    pub shell: Option<TermId>,
    /// Agent used last.
    pub agent: Option<TermId>,
    /// Selected launcher row.
    pub launcher: usize,
    /// Tab to return to from a terminal or agent.
    back: Option<(PaneId, TabId)>,
    next: u64,
}

/// An agent the launcher offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEntry {
    /// Profile name.
    pub name: String,
    /// Display name.
    pub title: &'static str,
    /// Program.
    pub command: String,
    /// Arguments to run it in a terminal.
    pub args: Vec<String>,
    /// Found on `PATH`.
    pub installed: bool,
}

fn agent_title(name: &str) -> &'static str {
    match name {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "copilot" => "GitHub Copilot CLI",
        "gemini" => "Gemini CLI",
        "opencode" => "opencode",
        "aider" => "Aider",
        "hermes" => "Hermes",
        _ => "Agent",
    }
}

/// Agents the launcher lists, installed ones first.
pub fn agent_entries() -> Vec<AgentEntry> {
    let mut out: Vec<AgentEntry> = AgentProfile::builtin()
        .into_iter()
        .map(|p| AgentEntry {
            title: agent_title(&p.name),
            installed: find_program(&p.command).is_some(),
            // In a terminal an agent runs its own UI, without protocol flags.
            args: if p.transport == Transport::Terminal {
                p.args
            } else {
                Vec::new()
            },
            command: p.command,
            name: p.name,
        })
        .collect();
    out.sort_by_key(|e| !e.installed);
    out
}

/// Actions that still work while a terminal has the keyboard; every other
/// key goes to the program.
const KEPT: &[Action] = &[
    Action::TerminalToggle,
    Action::TerminalNew,
    Action::AgentsToggle,
    Action::AgentNew,
    Action::GitToggle,
    Action::TunnelsToggle,
    Action::DockerToggle,
    Action::DatabasesToggle,
    Action::TerminalCopy,
    Action::TerminalPaste,
    Action::PaletteCommands,
    Action::CommandCenter,
    // Pressed twice, its keys reach the program.
    Action::MagicKey,
    Action::PaletteFiles,
    Action::SettingsOpen,
    Action::AppQuit,
];

/// Tab and layout actions, kept only on chords that shells do not use.
const KEPT_LAYOUT: &[Action] = &[
    Action::TabClose,
    Action::TabNext,
    Action::TabPrev,
    Action::TabReload,
    Action::TabSwap,
    Action::GroupResize,
    Action::ZoomToggle,
    Action::TabMoveLeft,
    Action::TabMoveRight,
    Action::TabMoveUp,
    Action::TabMoveDown,
    Action::TabMovePrev,
    Action::TabMoveNext,
    Action::FocusNext,
    Action::FocusLeft,
    Action::FocusRight,
    Action::FocusUp,
    Action::FocusDown,
    Action::FocusExplorer,
    Action::ResizeLeft,
    Action::ResizeRight,
    Action::ResizeUp,
    Action::ResizeDown,
    Action::SplitVertical,
    Action::SplitHorizontal,
    Action::DockToggleLeft,
    Action::DockToggleBottom,
];

/// Whether `action` runs in a terminal tab instead of `chord` being typed.
/// Shells and agents use `Ctrl+letter` and `Alt+letter` themselves (`Ctrl+W`
/// deletes a word), so a layout action needs another chord.
fn is_kept(action: Action, chord: Chord) -> bool {
    let m = chord.mods;
    let typed = matches!(chord.key, Key::Char(_)) && !m.shift && !(m.ctrl && m.alt);
    KEPT.contains(&action) || (KEPT_LAYOUT.contains(&action) && !typed)
}

fn shell_name() -> String {
    std::env::var("SHELL")
        .ok()
        .and_then(|s| s.rsplit('/').next().map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell".into()
            } else {
                "sh".into()
            }
        })
}

fn inside(r: Rect, col: u16, row: u16) -> bool {
    col >= r.x && col < r.right() && row >= r.y && row < r.bottom()
}

/// `text` cut to `max` columns.
pub(crate) fn shorten(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + c.width().unwrap_or(0) >= max {
            break;
        }
        out.push(c);
    }
    out + "…"
}

/// Where launcher entry `i` is drawn in a tab's `body`, if it fits.
pub fn launcher_row(body: Rect, i: usize) -> Option<Rect> {
    let y = body.y + LAUNCHER_TOP + u16::try_from(i).ok()?;
    (y < body.bottom()).then(|| Rect::new(body.x, y, body.w, 1))
}

impl App {
    pub(crate) fn session(&self, id: TermId) -> Option<&TermSession> {
        self.terms.sessions.iter().find(|s| s.id == id)
    }

    pub(crate) fn session_mut(&mut self, id: TermId) -> Option<&mut TermSession> {
        self.terms.sessions.iter_mut().find(|s| s.id == id)
    }

    /// What the active tab of `pane` shows.
    pub(crate) fn content_in(&self, pane: PaneId) -> Option<TabContent> {
        self.ws.pane(pane)?.active_tab().map(|t| t.content)
    }

    /// Session on screen in `pane`.
    pub(crate) fn session_in(&self, pane: PaneId) -> Option<&TermSession> {
        match self.content_in(pane)? {
            TabContent::Session(n) => self.session(TermId(n)),
            _ => None,
        }
    }

    /// Session in the focused pane's active tab.
    pub fn shown_session(&self) -> Option<&TermSession> {
        self.session_in(self.ws.focused())
    }

    /// The keyboard goes to a program.
    pub(crate) fn terminal_has_keys(&self) -> bool {
        self.focus == Focus::Editor && self.shown_session().is_some()
    }

    pub(crate) fn body_of(&self, pane: PaneId) -> Rect {
        self.frame.pane(pane).map_or_else(Rect::default, |p| p.body)
    }

    /// Name of a session or launcher tab; `None` for documents.
    pub(crate) fn tool_title(&self, content: TabContent) -> Option<String> {
        Some(match content {
            TabContent::Document(_) | TabContent::Preview(_) => return None,
            TabContent::Agents => "✦ Agents".into(),
            TabContent::Git => "± Git".into(),
            TabContent::Search => "⌕ Search".into(),
            TabContent::Tunnels => "⇄ Tunnels".into(),
            TabContent::Docker => "▣ Docker".into(),
            TabContent::Databases => "≡ Databases".into(),
            TabContent::Session(n) => {
                let s = self.session(TermId(n))?;
                let icon = match (&s.exited, &s.kind) {
                    (Some(_), _) => "◌",
                    (None, SessionKind::Shell) => "⌨",
                    (None, SessionKind::Agent(_)) => "✦",
                    (None, SessionKind::Docker) => "▣",
                    (None, SessionKind::Code) => "▸",
                    (None, SessionKind::Remote(_) | SessionKind::Tunnel(_)) => "⇄",
                };
                format!("{icon} {}", shorten(&s.label, TITLE_WIDTH))
            }
        })
    }

    pub(crate) fn is_shell(&self, content: TabContent) -> bool {
        matches!(content, TabContent::Session(n)
            if self.session(TermId(n)).is_some_and(|s| s.kind.is_shell()))
    }

    fn is_agent(&self, content: TabContent) -> bool {
        content == TabContent::Agents
            || matches!(content, TabContent::Session(n)
                if self.session(TermId(n)).is_some_and(|s| s.kind.is_agent()))
    }

    // ----- placing tabs ---------------------------------------------------

    /// Opens a tab for a tool: in the focused pane if that is empty or shows
    /// a similar one, else beside a similar one, else in a new pane on side
    /// `dir` of the document (or beside it, when there is no room to split).
    pub(crate) fn open_tool(
        &mut self,
        content: TabContent,
        similar: fn(&App, TabContent) -> bool,
        dir: Direction,
    ) {
        self.remember_tab();
        let focused = self.ws.focused();
        let here = self.content_in(focused).is_none_or(|c| similar(self, c));
        let beside = || {
            let mut tabs = self.ws.tabs();
            tabs.find(|(_, t)| similar(self, t.content)).map(|(p, _)| p)
        };
        let pane = if here { Some(focused) } else { beside() };
        let pane = pane.unwrap_or_else(|| self.split_for_tool(self.document_pane(), dir));
        self.ws.open(pane, content);
        self.focus = Focus::Editor;
    }

    fn split_for_tool(&mut self, pane: PaneId, dir: Direction) -> PaneId {
        let rect = self.frame.pane(pane).map_or_else(Rect::default, |p| p.rect);
        let down = dir == Direction::Down;
        let room = if down {
            rect.h >= SPLIT_MIN.0
        } else {
            rect.w >= SPLIT_MIN.1
        };
        let Some(new) = room.then(|| self.ws.split_off(pane, dir)).flatten() else {
            return pane;
        };
        let back = if down { Direction::Up } else { Direction::Left };
        if let Some(node) = self.ws.tree.divider_beside(new, back) {
            self.ws.tree.set_ratio(node, if down { 0.65 } else { 0.55 });
        }
        new
    }

    /// Notes the tab [`leave_tool`](Self::leave_tool) goes back to.
    pub(crate) fn remember_tab(&mut self) {
        if let Some(t) = self.ws.active_tab().filter(|t| t.content.doc().is_some()) {
            self.terms.back = Some((self.ws.focused(), t.id));
        }
    }

    /// Back to the tab used before the terminal or agent, or any document.
    pub(crate) fn leave_tool(&mut self) {
        let back = self.terms.back.take();
        if back.is_some_and(|(pane, tab)| self.ws.activate(pane, tab)) {
            return;
        }
        let document = self
            .ws
            .tabs()
            .find(|(_, t)| t.content.doc().is_some())
            .map(|(p, t)| (p, t.id));
        if let Some((pane, tab)) = document {
            self.ws.activate(pane, tab);
        }
    }

    /// Shows session `id`. Returns false if it is gone.
    pub(crate) fn show_session(&mut self, id: Option<TermId>) -> bool {
        let Some(TermId(n)) = id else { return false };
        let content = TabContent::Session(n);
        let at = self.ws.tabs().find(|(_, t)| t.content == content);
        let Some((pane, tab)) = at.map(|(p, t)| (p, t.id)) else {
            return false;
        };
        self.remember_tab();
        self.focus = Focus::Editor;
        self.ws.activate(pane, tab)
    }

    pub(crate) fn spawn(
        &mut self,
        kind: SessionKind,
        label: String,
        command: Option<String>,
        args: Vec<String>,
    ) -> TermId {
        self.terms.next += 1;
        let id = TermId(self.terms.next);
        // The first frame gives it its tab's size.
        let (rows, cols) = (24, 80);
        self.terms.sessions.push(TermSession {
            id,
            kind,
            label,
            run: (command.clone(), args.clone()),
            emu: Emulator::new(rows, cols, SCROLLBACK),
            exited: None,
            up: false,
            tail: Vec::new(),
            sel: None,
        });
        self.term_out.push(TermRequest::Spawn {
            id,
            spec: SpawnSpec {
                command,
                args,
                cwd: self.root.clone(),
                rows,
                cols,
            },
        });
        id
    }

    fn close_dock(&mut self) {
        self.ws.bottom.open = false;
        self.focus = Focus::Editor;
    }

    /// Shows the terminal used last (starting a shell if there is none), or
    /// goes back to the document when one already has the keyboard.
    pub(crate) fn toggle_terminal(&mut self) {
        let active = self.ws.active_tab().map(|t| t.content);
        if self.focus == Focus::Editor && active.is_some_and(|c| self.is_shell(c)) {
            return self.leave_tool();
        }
        if !self.show_session(self.terms.shell) {
            self.new_terminal();
        }
    }

    /// Starts another shell in its own tab.
    pub(crate) fn new_terminal(&mut self) {
        let id = self.spawn(SessionKind::Shell, shell_name(), None, Vec::new());
        self.terms.shell = Some(id);
        let content = TabContent::Session(id.0);
        self.open_tool(content, App::is_shell, Direction::Down);
    }

    /// Shows the agent used last (or the list of agents), or goes back to
    /// the document when one already has the keyboard.
    pub(crate) fn toggle_agents(&mut self) {
        let active = self.ws.active_tab().map(|t| t.content);
        if self.focus == Focus::Editor && active.is_some_and(|c| self.is_agent(c)) {
            return self.leave_tool();
        }
        self.focus_agents();
    }

    /// Shows the agent used last, or the list of agents.
    pub(crate) fn focus_agents(&mut self) {
        if !self.show_session(self.terms.agent) {
            self.new_agent();
        }
    }

    /// Opens the list of agents to start.
    pub(crate) fn new_agent(&mut self) {
        self.open_tool(TabContent::Agents, App::is_agent, Direction::Right);
    }

    /// Fills the pane just split off a terminal or agent: another one.
    pub(crate) fn split_session(&mut self, from: TabContent) {
        if self.is_shell(from) {
            self.new_terminal();
        } else {
            self.new_agent();
        }
    }

    /// Starts launcher entry `row`.
    pub(crate) fn launch_agent(&mut self, row: usize) {
        let Some(e) = agent_entries().into_iter().nth(row) else {
            return;
        };
        if !e.installed {
            self.warn(format!(
                "{} is not installed (`{}` is not on PATH)",
                e.title, e.command
            ));
            return;
        }
        let id = self.spawn(
            SessionKind::Agent(e.name.clone()),
            e.title.to_string(),
            Some(e.command),
            e.args,
        );
        self.terms.agent = Some(id);
        // The agent takes the place of the list it was picked from.
        let content = TabContent::Session(id.0);
        match self.ws.active_tab() {
            Some(t) if t.content == TabContent::Agents => {
                let tab = t.id;
                self.ws.set_content(tab, content);
            }
            _ => self.open_tool(content, App::is_agent, Direction::Right),
        }
    }

    /// Starts an agent without needing one installed.
    #[cfg(test)]
    pub(crate) fn fake_agent(&mut self, label: &str) -> TermId {
        let kind = SessionKind::Agent("fake".into());
        let id = self.spawn(kind, label.into(), Some("fake".into()), Vec::new());
        self.terms.agent = Some(id);
        let tab = self.ws.active_tab().expect("the launcher").id;
        self.ws.set_content(tab, TabContent::Session(id.0));
        id
    }

    /// Name of the agent working in `tab`.
    pub(crate) fn running_agent(&self, content: TabContent) -> Option<&str> {
        let TabContent::Session(n) = content else {
            return None;
        };
        let s = self.session(TermId(n))?;
        let agent = matches!(s.kind, SessionKind::Agent(_)) && s.exited.is_none();
        agent.then_some(s.label.as_str())
    }

    /// Ends session `id` and starts the same program in its tab.
    pub(crate) fn restart_session(&mut self, tab: TabId, id: TermId) {
        let Some(i) = self.terms.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        let old = self.terms.sessions.remove(i);
        self.term_out.push(TermRequest::Kill { id });
        let (command, args) = old.run;
        let label = match old.kind {
            // The old one may name a folder it had gone to.
            SessionKind::Shell => shell_name(),
            _ => old.label,
        };
        let new = self.spawn(old.kind, label, command, args);
        self.ws.set_content(tab, TabContent::Session(new.0));
        for last in [&mut self.terms.shell, &mut self.terms.agent] {
            if *last == Some(id) {
                *last = Some(new);
            }
        }
    }

    /// Ends session `id` and closes its tab.
    pub(crate) fn close_session(&mut self, id: TermId) {
        let Some(i) = self.terms.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        let s = self.terms.sessions.remove(i);
        self.term_out.push(TermRequest::Kill { id });
        let content = TabContent::Session(id.0);
        let at = self.ws.tabs().find(|(_, t)| t.content == content);
        if let Some((pane, tab)) = at.map(|(p, t)| (p, t.id)) {
            self.ws.close(pane, tab);
        }
        let shell = s.kind.is_shell();
        let rest = self.terms.sessions.iter().rev();
        let next = rest
            .filter(|o| o.kind.is_shell() == shell && o.kind.is_agent() != shell)
            .map(|o| o.id)
            .next();
        let last = if shell {
            &mut self.terms.shell
        } else {
            &mut self.terms.agent
        };
        if *last == Some(id) {
            *last = next;
        }
    }

    /// Output or exit of a session.
    pub fn term_event(&mut self, ev: TermEvent) {
        match ev {
            TermEvent::Output { id, bytes } => {
                let Some(s) = self.session_mut(id) else {
                    return;
                };
                let reply = s.emu.process(&bytes);
                let remote = matches!(s.kind, SessionKind::Remote(_) | SessionKind::Tunnel(_));
                if s.kind == SessionKind::Shell {
                    if let Some(t) = s.emu.title().map(str::trim).filter(|t| !t.is_empty()) {
                        s.label = t.to_string();
                    }
                }
                if !reply.is_empty() {
                    self.term_out.push(TermRequest::Input { id, bytes: reply });
                }
                if remote {
                    self.ssh_output(id, &bytes);
                }
            }
            TermEvent::Exited { id, code, error } => {
                let Some(s) = self.session_mut(id) else {
                    return;
                };
                s.exited = Some(match (error, code) {
                    (Some(e), _) => e,
                    (None, Some(c)) => format!("exited with code {c}"),
                    (None, None) => "ended".into(),
                });
                self.term_out.push(TermRequest::Kill { id });
                self.ssh_ended(id);
            }
        }
    }

    fn send(&mut self, id: TermId, bytes: Vec<u8>) {
        self.disarm();
        if let Some(s) = self.session_mut(id) {
            s.emu.scroll_to_bottom();
            s.sel = None;
        }
        self.term_out.push(TermRequest::Input { id, bytes });
    }

    /// A key while a session has the keyboard.
    pub(crate) fn terminal_key(&mut self, key: KeyInput) {
        let Some(s) = self.shown_session() else {
            return;
        };
        let (id, c) = (s.id, key.chord);
        let ended = s.exited.is_some();
        if ended && matches!(c.key, Key::Enter | Key::Esc) {
            return self.close_session(id);
        }
        let action = self.keymap.resolve(&[Scope::Global], c);
        if let Some(a) = action.filter(|a| ended || is_kept(*a, c)) {
            return self.run(a);
        }
        if ended {
            return;
        }
        // Ctrl+C copies when something is selected, like VS Code.
        if c.key == Key::Char('c') && c.mods.ctrl && !c.mods.shift && s.sel.is_some() {
            return self.terminal_copy();
        }
        self.type_key(key);
    }

    /// Sends `key` to the program on screen, whatever it is bound to.
    pub(crate) fn type_key(&mut self, key: KeyInput) {
        let Some(s) = self.shown_session().filter(|s| s.exited.is_none()) else {
            return;
        };
        if let Some(bytes) = s.emu.encode_key(key.chord, key.text) {
            self.send(s.id, bytes);
        }
    }

    /// A key in the list of agents.
    pub(crate) fn launcher_key(&mut self, key: KeyInput) {
        let last = agent_entries().len().saturating_sub(1);
        match key.chord.key {
            Key::Up => self.terms.launcher = self.terms.launcher.saturating_sub(1),
            Key::Down => self.terms.launcher = (self.terms.launcher + 1).min(last),
            Key::Enter => self.launch_agent(self.terms.launcher),
            Key::Esc => self.leave_tool(),
            _ => {}
        }
    }

    /// Pasted text for the shown session.
    pub(crate) fn terminal_paste_text(&mut self, text: &str) {
        if let Some(s) = self.shown_session().filter(|s| s.exited.is_none()) {
            let (id, bytes) = (s.id, s.emu.encode_paste(text));
            self.send(id, bytes);
        }
    }

    /// Pastes the clipboard into the shown session.
    pub(crate) fn terminal_paste(&mut self) {
        let text = self.clipboard.clone();
        self.terminal_paste_text(&text);
    }

    /// Copies the selection of the shown session.
    pub(crate) fn terminal_copy(&mut self) {
        let Some(s) = self.shown_session() else {
            return;
        };
        let Some((a, b)) = s.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) }) else {
            return self.info("Select text to copy (drag with the mouse)");
        };
        let text = s.emu.text(a, (b.0, b.1 + 1));
        let id = s.id;
        let lines = text.lines().count().max(1);
        self.copy_text(text);
        if let Some(s) = self.session_mut(id) {
            s.sel = None;
        }
        self.info(format!(
            "Copied {lines} line{}",
            if lines == 1 { "" } else { "s" }
        ));
    }

    // ----- mouse ----------------------------------------------------------

    /// A press in the body of a tab without a document. Returns whether a
    /// drag may follow.
    pub(crate) fn tool_click(
        &mut self,
        pane: PaneId,
        col: u16,
        row: u16,
        button: MouseButton,
    ) -> bool {
        self.ws.focus(pane);
        self.focus = Focus::Editor;
        let click: Option<fn(&mut App, PaneId, u16, u16)> = match self.content_in(pane) {
            Some(TabContent::Git) => Some(App::git_click),
            Some(TabContent::Search) => Some(App::search_click),
            Some(TabContent::Tunnels) => Some(App::tunnels_click),
            Some(TabContent::Docker) => Some(App::docker_click),
            Some(TabContent::Databases) => Some(App::db_click),
            _ => None,
        };
        if let Some(click) = click {
            if button == MouseButton::Left {
                click(self, pane, col, row);
            }
            return false;
        }
        let a = self.body_of(pane);
        let Some(s) = self.session_in(pane) else {
            let entries = 0..agent_entries().len();
            let hit = |i: &usize| launcher_row(a, *i).is_some_and(|r| r.y == row);
            if let Some(i) = entries.into_iter().find(hit) {
                self.terms.launcher = i;
                self.launch_agent(i);
            }
            return false;
        };
        let id = s.id;
        let (r, c) = (row - a.y, col - a.x);
        if s.emu.wants_mouse() && s.exited.is_none() {
            let ev = MouseEvent {
                button,
                press: true,
                drag: false,
                col: c,
                row: r,
            };
            if let Some(bytes) = s.emu.encode_mouse(ev) {
                self.term_out.push(TermRequest::Input { id, bytes });
            }
        } else if button == MouseButton::Left {
            if let Some(s) = self.session_mut(id) {
                s.sel = Some(((r, c), (r, c)));
            }
        }
        true
    }

    /// Pointer moved with the left button held (`release`: let go).
    pub(crate) fn terminal_drag(&mut self, pane: PaneId, col: u16, row: u16, release: bool) {
        let Some(id) = self.session_in(pane).map(|s| s.id) else {
            return;
        };
        let a = self.body_of(pane);
        if a.is_empty() {
            return;
        }
        let r = row.clamp(a.y, a.bottom() - 1) - a.y;
        let c = col.clamp(a.x, a.right() - 1) - a.x;
        let Some(s) = self.session_mut(id) else {
            return;
        };
        if s.emu.wants_mouse() && s.exited.is_none() {
            let ev = MouseEvent {
                button: MouseButton::Left,
                press: !release,
                drag: !release,
                col: c,
                row: r,
            };
            if let Some(bytes) = s.emu.encode_mouse(ev) {
                self.term_out.push(TermRequest::Input { id, bytes });
            }
            return;
        }
        if let Some((anchor, _)) = s.sel {
            // A click without moving selects nothing.
            s.sel = (!release || anchor != (r, c)).then_some((anchor, (r, c)));
        }
    }

    /// The wheel over a terminal: the program's own scrolling if it asked
    /// for the mouse or uses the full screen, else the history.
    pub(crate) fn terminal_wheel(&mut self, pane: PaneId, col: u16, row: u16, up: bool) {
        let Some(s) = self.session_in(pane) else {
            return;
        };
        let (id, a) = (s.id, self.body_of(pane));
        let (r, c) = (row.saturating_sub(a.y), col.saturating_sub(a.x));
        let live = s.exited.is_none();
        if live && s.emu.wants_mouse() {
            let button = if up {
                MouseButton::WheelUp
            } else {
                MouseButton::WheelDown
            };
            let ev = MouseEvent {
                button,
                press: true,
                drag: false,
                col: c,
                row: r,
            };
            if let Some(bytes) = s.emu.encode_mouse(ev) {
                self.term_out.push(TermRequest::Input { id, bytes });
            }
        } else if live && s.emu.alternate_screen() {
            let arrow: &[u8] = if up { b"\x1b[A" } else { b"\x1b[B" };
            let bytes = arrow.repeat(WHEEL_LINES as usize);
            self.term_out.push(TermRequest::Input { id, bytes });
        } else if let Some(s) = self.session_mut(id) {
            s.emu.scroll(if up { WHEEL_LINES } else { -WHEEL_LINES });
        }
    }

    // ----- layout ---------------------------------------------------------

    /// Gives every session on screen the size of its tab.
    pub(crate) fn prepare_terminals(&mut self) {
        if let Some((id, kind)) = self.shown_session().map(|s| (s.id, s.kind.clone())) {
            if kind.is_shell() {
                self.terms.shell = Some(id);
            } else if kind.is_agent() {
                self.terms.agent = Some(id);
            }
        }
        let shown: Vec<(TermId, Rect)> = self
            .frame
            .panes
            .iter()
            .filter(|p| !p.body.is_empty())
            .filter_map(|p| Some((self.session_in(p.pane)?.id, p.body)))
            .collect();
        for (id, Rect { h, w, .. }) in shown {
            let Some(s) = self.session_mut(id).filter(|s| s.emu.size() != (h, w)) else {
                continue;
            };
            s.emu.resize(h, w);
            if s.exited.is_none() {
                self.term_out.push(TermRequest::Resize {
                    id,
                    rows: h,
                    cols: w,
                });
            }
        }
    }

    // ----- status bar -----------------------------------------------------

    /// Status-bar buttons and their labels, left to right.
    pub fn status_items(&self) -> Vec<(StatusItem, String)> {
        let (e, w) = self.problem_totals();
        let shells = self
            .terms
            .sessions
            .iter()
            .filter(|s| s.kind.is_shell())
            .count();
        let agents = self.terms.sessions.iter();
        let agents = agents.filter(|s| s.kind.is_agent()).count();
        let count = |n: usize| {
            if n > 1 {
                format!(" {n}")
            } else {
                String::new()
            }
        };
        // Names give way to the message and position on a narrow screen.
        let wide = self.frame.status.w >= FULL_LABELS;
        let (terminal, agent) = if wide {
            ("⌨ Terminal", "✦ Agents")
        } else {
            ("⌨", "✦")
        };
        let agents_label = if agents > 0 {
            format!(" {agent} {agents} ")
        } else {
            format!(" {agent} ")
        };
        let tunnels = self.tunnels_label().map(|l| (StatusItem::Tunnels, l));
        let rest = [
            (StatusItem::Problems, format!(" ✖ {e} ⚠ {w} ")),
            (
                StatusItem::Terminal,
                format!(" {terminal}{} ", count(shells)),
            ),
            (StatusItem::Agents, agents_label),
            (StatusItem::Git, self.git_label()),
        ];
        tunnels.into_iter().chain(rest).collect()
    }

    /// Whether what the button opens is on screen.
    pub fn status_item_active(&self, item: StatusItem) -> bool {
        let shown = |like: fn(&App, TabContent) -> bool| {
            let mut tabs = self.ws.panes().filter_map(|p| p.active_tab());
            tabs.any(|t| like(self, t.content))
        };
        match item {
            StatusItem::Problems => self.ws.bottom.open && self.panel.active == Panel::Problems,
            StatusItem::Terminal => shown(App::is_shell),
            StatusItem::Agents => shown(App::is_agent),
            StatusItem::Git => shown(|_, c| c == TabContent::Git),
            StatusItem::Tunnels => shown(|_, c| c == TabContent::Tunnels),
        }
    }

    /// Positions of the status-bar buttons this frame.
    pub fn status_item_rects(&self) -> Vec<(StatusItem, Rect, String)> {
        let area = self.frame.status;
        let mut x = area.x + 1;
        self.status_items()
            .into_iter()
            .map(|(item, label)| {
                let w = label.width() as u16;
                let r = Rect::new(x, area.y, w, 1);
                x += w;
                (item, r, label)
            })
            .collect()
    }

    /// A click on the status bar. Returns whether it hit a button.
    pub(crate) fn status_click(&mut self, col: u16, row: u16) -> bool {
        let Some((item, _, _)) = self
            .status_item_rects()
            .into_iter()
            .find(|(_, r, _)| inside(*r, col, row))
        else {
            return false;
        };
        match item {
            StatusItem::Problems if self.status_item_active(item) => self.close_dock(),
            StatusItem::Problems => self.show_panel(Panel::Problems),
            StatusItem::Terminal => self.toggle_terminal(),
            StatusItem::Agents => self.toggle_agents(),
            StatusItem::Git => self.toggle_git(),
            StatusItem::Tunnels => self.toggle_tunnels(),
        }
        true
    }
}
