//! Terminal and agent sessions in the bottom panel, and the quick buttons on
//! the status bar.
//!
//! The app never touches a process: it queues [`TermRequest`]s in
//! `term_out` for the UI loop, which owns the `PtyManager`, and gets output
//! back through [`App::term_event`]. The emulators (screen state) live here,
//! so everything but the process itself is testable.

use clycody_agent::driver::{AgentProfile, Transport};
use clycody_layout::{Action, Key, Rect, Scope};
use clycody_term::{Emulator, MouseButton, MouseEvent, SpawnSpec, TermEvent, TermId, find_program};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::nav::Panel;

/// Lines of history kept per session.
const SCROLLBACK: usize = 5000;
/// Lines the wheel scrolls.
const WHEEL_LINES: isize = 3;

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
    /// The panel changed size.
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

/// Which list a session belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionKind {
    /// A shell in the Terminal panel.
    Shell,
    /// An agent CLI in the Agents panel (profile name).
    Agent(String),
}

/// One running (or finished) program.
#[derive(Debug)]
pub struct TermSession {
    /// Id.
    pub id: TermId,
    /// Terminal or agent.
    pub kind: SessionKind,
    /// Name on its chip.
    pub label: String,
    /// Screen.
    pub emu: Emulator,
    /// Why it ended, once it has.
    pub exited: Option<String>,
    /// Selected cells: anchor and head `(row, col)` on the visible screen.
    pub sel: Option<((u16, u16), (u16, u16))>,
}

/// A clickable part of the panel header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// Show this session.
    Session(TermId),
    /// Close it.
    Close(TermId),
    /// Start another (terminal) / show the launcher (agents).
    New,
}

/// A quick button on the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusItem {
    /// Problems panel (shows the error and warning counts).
    Problems,
    /// Terminal panel.
    Terminal,
    /// Agents panel.
    Agents,
}

/// All sessions.
#[derive(Debug, Default)]
pub struct Terminals {
    /// Sessions, in creation order.
    pub sessions: Vec<TermSession>,
    /// Session shown in the Terminal panel.
    pub shell: Option<TermId>,
    /// Session shown in the Agents panel (`None`: the launcher).
    pub agent: Option<TermId>,
    /// Selected launcher row.
    pub launcher: usize,
    /// Screen area of the panel body this frame.
    pub area: Rect,
    /// Header chips placed this frame.
    pub chips: Vec<(Chip, Rect)>,
    /// Launcher rows placed this frame.
    pub launcher_rows: Vec<Rect>,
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
    Action::TerminalCopy,
    Action::TerminalPaste,
    Action::PaletteCommands,
    Action::PaletteFiles,
    Action::DockToggleBottom,
    Action::FocusUp,
    Action::ResizeUp,
    Action::ResizeDown,
    Action::SettingsOpen,
    Action::AppQuit,
];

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

impl App {
    fn session(&self, id: TermId) -> Option<&TermSession> {
        self.terms.sessions.iter().find(|s| s.id == id)
    }

    fn session_mut(&mut self, id: TermId) -> Option<&mut TermSession> {
        self.terms.sessions.iter_mut().find(|s| s.id == id)
    }

    /// Session the bottom panel shows, if it shows one.
    pub fn shown_session(&self) -> Option<&TermSession> {
        let id = match self.panel.active {
            Panel::Terminal => self.terms.shell?,
            Panel::Agents => self.terms.agent?,
            _ => return None,
        };
        self.session(id)
    }

    fn shown_id(&self) -> Option<TermId> {
        self.shown_session().map(|s| s.id)
    }

    /// The keyboard goes to a terminal panel.
    pub(crate) fn terminal_has_keys(&self) -> bool {
        self.focus == Focus::Panel
            && self.ws.bottom.open
            && matches!(self.panel.active, Panel::Terminal | Panel::Agents)
    }

    fn term_size(&self) -> (u16, u16) {
        let a = self.terms.area;
        if a.is_empty() { (12, 80) } else { (a.h, a.w) }
    }

    fn spawn(
        &mut self,
        kind: SessionKind,
        label: String,
        command: Option<String>,
        args: Vec<String>,
    ) -> TermId {
        self.terms.next += 1;
        let id = TermId(self.terms.next);
        let (rows, cols) = self.term_size();
        self.terms.sessions.push(TermSession {
            id,
            kind,
            label,
            emu: Emulator::new(rows, cols, SCROLLBACK),
            exited: None,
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

    /// Opens the Terminal panel (starting a shell if there is none), or
    /// closes it when it already has focus.
    pub(crate) fn toggle_terminal(&mut self) {
        if self.terminal_has_keys() && self.panel.active == Panel::Terminal {
            return self.close_dock();
        }
        self.show_panel(Panel::Terminal);
        if self.terms.shell.is_none() {
            self.new_terminal();
        }
    }

    /// Starts another shell and shows it.
    pub(crate) fn new_terminal(&mut self) {
        let id = self.spawn(SessionKind::Shell, shell_name(), None, Vec::new());
        self.terms.shell = Some(id);
        self.show_panel(Panel::Terminal);
    }

    /// Opens the Agents panel, or closes it when it already has focus.
    pub(crate) fn toggle_agents(&mut self) {
        if self.terminal_has_keys() && self.panel.active == Panel::Agents {
            return self.close_dock();
        }
        self.show_panel(Panel::Agents);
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
        self.show_panel(Panel::Agents);
    }

    /// Ends session `id` and removes it.
    pub(crate) fn close_session(&mut self, id: TermId) {
        let Some(i) = self.terms.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        let s = self.terms.sessions.remove(i);
        self.term_out.push(TermRequest::Kill { id });
        let shell = s.kind == SessionKind::Shell;
        let next = self
            .terms
            .sessions
            .iter()
            .rev()
            .find(|o| (o.kind == SessionKind::Shell) == shell)
            .map(|o| o.id);
        if shell && self.terms.shell == Some(id) {
            self.terms.shell = next;
            if next.is_none() && self.panel.active == Panel::Terminal {
                self.close_dock();
            }
        } else if !shell && self.terms.agent == Some(id) {
            self.terms.agent = next;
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
                if s.kind == SessionKind::Shell {
                    if let Some(t) = s.emu.title().map(str::trim).filter(|t| !t.is_empty()) {
                        s.label = t.to_string();
                    }
                }
                if !reply.is_empty() {
                    self.term_out.push(TermRequest::Input { id, bytes: reply });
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
            }
        }
    }

    fn send(&mut self, id: TermId, bytes: Vec<u8>) {
        if let Some(s) = self.session_mut(id) {
            s.emu.scroll_to_bottom();
            s.sel = None;
        }
        self.term_out.push(TermRequest::Input { id, bytes });
    }

    /// A key while a terminal panel has focus.
    pub(crate) fn terminal_key(&mut self, key: KeyInput) {
        if let Some(a) = self
            .keymap
            .resolve(&[Scope::Global], key.chord)
            .filter(|a| KEPT.contains(a))
        {
            return self.run(a);
        }
        let Some(id) = self.shown_id() else {
            return self.launcher_key(key);
        };
        let s = self.session(id).expect("shown");
        if s.exited.is_some() {
            if matches!(key.chord.key, Key::Enter | Key::Esc) {
                self.close_session(id);
            }
            return;
        }
        // Ctrl+C copies when something is selected, like VS Code.
        let c = key.chord;
        if c.key == Key::Char('c') && c.mods.ctrl && !c.mods.shift && s.sel.is_some() {
            return self.terminal_copy();
        }
        if let Some(bytes) = s.emu.encode_key(key.chord, key.text) {
            self.send(id, bytes);
        }
    }

    fn launcher_key(&mut self, key: KeyInput) {
        let last = agent_entries().len().saturating_sub(1);
        match key.chord.key {
            Key::Up => self.terms.launcher = self.terms.launcher.saturating_sub(1),
            Key::Down => self.terms.launcher = (self.terms.launcher + 1).min(last),
            Key::Enter => self.launch_agent(self.terms.launcher),
            Key::Esc => self.focus = Focus::Editor,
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

    /// A press in a terminal panel's header or body. Returns whether it was
    /// handled.
    pub(crate) fn terminal_click(&mut self, col: u16, row: u16, button: MouseButton) -> bool {
        if let Some(&(chip, _)) = self.terms.chips.iter().find(|(_, r)| inside(*r, col, row)) {
            self.focus = Focus::Panel;
            match chip {
                Chip::Session(id) if self.panel.active == Panel::Terminal => {
                    self.terms.shell = Some(id);
                }
                Chip::Session(id) => self.terms.agent = Some(id),
                Chip::Close(id) => self.close_session(id),
                Chip::New if self.panel.active == Panel::Terminal => self.new_terminal(),
                Chip::New => self.terms.agent = None,
            }
            return true;
        }
        let a = self.terms.area;
        if !inside(a, col, row) {
            return false;
        }
        let (r, c) = (row - a.y, col - a.x);
        self.focus = Focus::Panel;
        let Some(id) = self.shown_id() else {
            // The launcher.
            if let Some(i) = self.terms.launcher_rows.iter().position(|x| x.y == row) {
                self.terms.launcher = i;
                self.launch_agent(i);
            }
            return true;
        };
        let s = self.session(id).expect("shown");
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
    pub(crate) fn terminal_drag(&mut self, col: u16, row: u16, release: bool) {
        let Some(id) = self.shown_id() else {
            return;
        };
        let a = self.terms.area;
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
    pub(crate) fn terminal_wheel(&mut self, col: u16, row: u16, up: bool) {
        let Some(id) = self.shown_id() else {
            return;
        };
        let a = self.terms.area;
        let (r, c) = (row.saturating_sub(a.y), col.saturating_sub(a.x));
        let s = self.session(id).expect("shown");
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

    /// Places the header chips and keeps every screen the panel's size.
    pub(crate) fn prepare_terminals(&mut self) {
        self.terms.chips.clear();
        self.terms.launcher_rows.clear();
        self.terms.area = Rect::default();
        let Some(dock) = self.frame.bottom_dock else {
            return;
        };
        if !matches!(self.panel.active, Panel::Terminal | Panel::Agents) {
            return;
        }
        let area = Rect::new(dock.x, dock.y + 1, dock.w, dock.h.saturating_sub(1));
        self.terms.area = area;
        if !area.is_empty() {
            for s in &mut self.terms.sessions {
                if s.emu.size() != (area.h, area.w) {
                    s.emu.resize(area.h, area.w);
                    if s.exited.is_none() {
                        self.term_out.push(TermRequest::Resize {
                            id: s.id,
                            rows: area.h,
                            cols: area.w,
                        });
                    }
                }
            }
        }
        // Chips, right-aligned in the header: "name ×" per session, then "+".
        let shell = self.panel.active == Panel::Terminal;
        let mut chips: Vec<(Chip, String)> = Vec::new();
        for s in self
            .terms
            .sessions
            .iter()
            .filter(|s| (s.kind == SessionKind::Shell) == shell)
        {
            let mark = if s.exited.is_some() { "◌ " } else { "" };
            chips.push((Chip::Session(s.id), format!(" {mark}{} ", s.label)));
            chips.push((Chip::Close(s.id), "× ".into()));
        }
        let new = if shell { " + " } else { " + agent " };
        chips.push((Chip::New, new.into()));
        let width: u16 = chips.iter().map(|(_, l)| l.width() as u16).sum();
        let tabs_end = self.panel.tabs.last().map_or(dock.x, |t| t.1.right() + 2);
        let mut x = dock.right().saturating_sub(width + 1).max(tabs_end);
        for (chip, label) in chips {
            let w = label.width() as u16;
            if x + w > dock.right() {
                break;
            }
            self.terms.chips.push((chip, Rect::new(x, dock.y, w, 1)));
            x += w;
        }
        if !shell && self.terms.agent.is_none() {
            let n = agent_entries().len();
            for i in 0..n.min(area.h.saturating_sub(2) as usize) {
                let y = area.y + 2 + i as u16;
                self.terms
                    .launcher_rows
                    .push(Rect::new(area.x, y, area.w, 1));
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
            .filter(|s| s.kind == SessionKind::Shell)
            .count();
        let agents = self.terms.sessions.len() - shells;
        let count = |n: usize| {
            if n > 1 {
                format!(" {n}")
            } else {
                String::new()
            }
        };
        let agents_label = if agents > 0 {
            format!(" ✦ Agents {agents} ")
        } else {
            " ✦ Agents ".into()
        };
        vec![
            (StatusItem::Problems, format!(" ✖ {e} ⚠ {w} ")),
            (
                StatusItem::Terminal,
                format!(" ⌨ Terminal{} ", count(shells)),
            ),
            (StatusItem::Agents, agents_label),
        ]
    }

    /// Whether the button's panel is on screen.
    pub fn status_item_active(&self, item: StatusItem) -> bool {
        self.ws.bottom.open
            && match item {
                StatusItem::Problems => self.panel.active == Panel::Problems,
                StatusItem::Terminal => self.panel.active == Panel::Terminal,
                StatusItem::Agents => self.panel.active == Panel::Agents,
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
        if self.status_item_active(item) {
            self.close_dock();
            return true;
        }
        match item {
            StatusItem::Problems => self.show_panel(Panel::Problems),
            StatusItem::Terminal => self.toggle_terminal(),
            StatusItem::Agents => self.toggle_agents(),
        }
        true
    }
}
