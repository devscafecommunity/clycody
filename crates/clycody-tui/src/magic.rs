//! The magic key: one chord that outlines the active tab, then plain keys.
//!
//! Arrows pick a landing place, the same ones dragging with the mouse offers:
//! a half of a group (a new split) or another group. Nothing moves until
//! Enter. [`COMMANDS`] holds the other things the key can do; two of them,
//! swapping and resizing, give the arrows another meaning ([`MagicMode`]).

use std::time::{Duration, Instant};

use clycody_layout::tree::SplitTree;
use clycody_layout::{Action, Chord, Direction, Key, Mods, PaneId, Rect, Scope, TabId, Workspace};

use crate::app::{App, Focus};
use crate::arrange::{DropTarget, half, opposite};
use crate::input::KeyInput;

/// Keys that run something else: key, action, and name on the status bar.
/// They work with Ctrl still held.
pub(crate) const COMMANDS: &[(char, Action, &str)] = &[
    (' ', Action::FocusNext, "next"),
    ('x', Action::TabClose, "close"),
    ('z', Action::ZoomToggle, "full"),
    ('s', Action::TabSwap, "swap"),
    ('r', Action::GroupResize, "size"),
    ('l', Action::TabReload, "reload"),
    ('j', Action::DockToggleBottom, "panel"),
    ('g', Action::CommandCenter, "all"),
];

/// The magic key pressed again within this time was pressed twice; later it is
/// the keyboard repeating a key held down.
const TWICE: Duration = Duration::from_millis(300);
/// How Space arrives while the magic key is held. Terminals do not report T
/// being down, only Ctrl.
const NEXT_HELD: Chord = Chord {
    mods: Mods {
        ctrl: true,
        ..Mods::NONE
    },
    key: Key::Char(' '),
};
/// With the magic key held, Space goes on this long after the last one.
const CYCLE: Duration = Duration::from_secs(2);

/// What the arrows do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagicMode {
    /// Choose where the tab lands.
    Move,
    /// Choose the tab to change places with.
    Swap(TabId),
    /// Push the borders of the group.
    Resize,
    /// Nothing: no tab is open, only [`COMMANDS`] work.
    Idle,
}

/// Split ratios and dock sizes, to go back to.
#[derive(Debug, Clone)]
pub(crate) struct Sizes {
    tree: SplitTree,
    left: u16,
    bottom: u16,
}

/// Part of a group a tab can land on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// Among its tabs, at this position.
    Strip(usize),
    /// A new group on this side.
    Side(Direction),
}

/// The tab being moved and where it would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Magic {
    /// Group it is in.
    pub from: PaneId,
    /// The tab.
    pub tab: TabId,
    /// What the arrows do.
    pub mode: MagicMode,
    /// When it started, until another key is pressed.
    pub(crate) fresh: Option<Instant>,
    pane: PaneId,
    spot: Spot,
}

/// What to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landing {
    /// Area to outline.
    pub zone: Rect,
    /// Enter changes something there.
    pub changes: bool,
    /// Where it goes in the tab strip.
    pub caret: Option<(u16, u16)>,
}

fn arrow(key: Key) -> Option<Direction> {
    Some(match key {
        Key::Left => Direction::Left,
        Key::Right => Direction::Right,
        Key::Up => Direction::Up,
        Key::Down => Direction::Down,
        _ => return None,
    })
}

impl App {
    /// Starts a mode on the active tab.
    pub(crate) fn start_magic(&mut self, mode: MagicMode) {
        let pane = self.ws.focused_pane();
        let active = pane.active_tab().map(|t| t.id);
        // Ids of real tabs start at 1.
        let (tab, mode) = match active {
            Some(tab) => (tab, mode),
            None => (TabId(0), MagicMode::Idle),
        };
        self.magic = Some(Magic {
            from: pane.id,
            tab,
            mode,
            fresh: Some(Instant::now()),
            pane: pane.id,
            spot: Spot::Strip(pane.active),
        });
        self.hover = None;
        self.completion = None;
        self.status = None;
    }

    /// Starts choosing a tab to change places with the active one.
    pub(crate) fn start_swap(&mut self) {
        let Some(tab) = self.ws.active_tab().map(|t| t.id) else {
            return self.info("No tab open");
        };
        let pane = self.ws.focused();
        let beside = |dir| Workspace::neighbour_of(pane, dir, &self.frame.pane_rects());
        let near = [
            Direction::Right,
            Direction::Left,
            Direction::Down,
            Direction::Up,
        ];
        let first = self
            .next_tab_in(pane, tab, 1)
            .or_else(|| self.next_tab_in(pane, tab, -1))
            .or_else(|| {
                near.into_iter()
                    .find_map(|d| self.shown_tab(beside(d)?, tab))
            });
        match first {
            Some(with) => {
                self.ws.unzoom();
                self.start_magic(MagicMode::Swap(with));
            }
            None => self.info("There is no other tab to swap with"),
        }
    }

    /// Starts pushing borders with plain arrows.
    pub(crate) fn start_resize(&mut self) {
        self.ws.unzoom();
        if self.ws.panes().count() == 1 && !self.ws.left.open && !self.ws.bottom.open {
            return self.info("No border to move: there is only one group");
        }
        self.start_magic(MagicMode::Resize);
        self.resize_undo = Some(Sizes {
            tree: self.ws.tree.clone(),
            left: self.ws.left.size,
            bottom: self.ws.bottom.size,
        });
    }

    /// Focuses the next window, around: the explorer, if it is open, then the
    /// groups in reading order. From the bottom panel, the group that had the
    /// focus.
    pub(crate) fn focus_next(&mut self) {
        let here = match self.focus {
            Focus::Explorer => None,
            Focus::Editor => Some(self.ws.focused()),
            Focus::Panel => return self.focus = Focus::Editor,
        };
        let explorer = self.ws.left.open.then_some(None);
        let groups = self.ws.tree.panes().into_iter().map(Some);
        let windows: Vec<Option<PaneId>> = explorer.into_iter().chain(groups).collect();
        if windows.len() == 1 {
            return self.info("There is no other window");
        }
        let at = windows.iter().position(|w| *w == here);
        match windows[at.map_or(0, |i| i + 1) % windows.len()] {
            Some(pane) => {
                self.ws.focus(pane);
                self.focus = Focus::Editor;
            }
            None => self.focus = Focus::Explorer,
        }
    }

    /// Space again with the magic key still held: on to the next window. Only
    /// the magic key starts this; Ctrl+Space by itself asks for completion.
    fn cycle_key(&mut self, key: KeyInput) -> bool {
        let last = self.cycling.take();
        let held = key.chord == NEXT_HELD && last.is_some_and(|t| t.elapsed() < CYCLE);
        if held {
            self.focus_next();
            self.cycling = Some(Instant::now());
        }
        held
    }

    /// Gives the active tab the whole screen, or puts everything back.
    pub(crate) fn toggle_zoom(&mut self) {
        self.ws.toggle_zoom();
        self.focus = Focus::Editor;
    }

    /// Handles a key while the magic key is active. Returns `false`, with the
    /// mode over, for keys that mean nothing here: they do what they always do.
    pub(crate) fn magic_key(&mut self, key: KeyInput) -> bool {
        if self.cycle_key(key) {
            return true;
        }
        let Some(m) = self.magic else {
            return false;
        };
        let bound = self.keymap.resolve(&[Scope::Global], key.chord);
        if bound == Some(Action::MagicKey) {
            if m.fresh.is_some_and(|t| t.elapsed() > TWICE) {
                return true;
            }
            self.cancel_magic(m);
            // Twice: a program gets the keys it could not see otherwise.
            if self.terminal_has_keys() {
                self.type_key(key);
            }
            return true;
        }
        let m = Magic { fresh: None, ..m };
        self.magic = Some(m);
        let mods = key.chord.mods;
        let plain = !mods.alt && !mods.shift;
        if let Some(dir) = arrow(key.chord.key).filter(|_| plain) {
            self.magic_arrow(m, dir);
            return true;
        }
        match key.chord.key {
            Key::Tab if plain => self.magic_tab(m, 1),
            Key::Tab | Key::BackTab if !mods.alt => self.magic_tab(m, -1),
            Key::Esc => self.cancel_magic(m),
            Key::Enter => self.accept_magic(m),
            Key::Char('=') if m.mode == MagicMode::Resize => self.equalize(),
            Key::Char(c) if plain => {
                self.magic = None;
                let Some((_, action, _)) = COMMANDS.iter().find(|(k, ..)| *k == c) else {
                    return false;
                };
                self.run(*action);
                self.cycling = (key.chord == NEXT_HELD).then(Instant::now);
            }
            _ => {
                self.magic = None;
                return false;
            }
        }
        true
    }

    fn magic_arrow(&mut self, m: Magic, dir: Direction) {
        let next = match m.mode {
            MagicMode::Move => {
                // The other groups are places to go.
                self.ws.unzoom();
                self.magic_step(m, dir)
            }
            MagicMode::Swap(with) => Magic {
                mode: MagicMode::Swap(self.swap_step(m, with, dir)),
                ..m
            },
            MagicMode::Resize => return self.resize_dir(dir),
            MagicMode::Idle => return,
        };
        self.magic = Some(next);
    }

    /// Tab key: along the group's tabs, or along every tab when swapping.
    fn magic_tab(&mut self, m: Magic, delta: isize) {
        let next = match m.mode {
            MagicMode::Move => self.magic_shift(m, delta),
            MagicMode::Swap(with) => {
                let all = self.ws.panes().flat_map(|p| &p.tabs).map(|t| t.id);
                let all: Vec<TabId> = all.filter(|t| *t != m.tab).collect();
                let at = all.iter().position(|t| *t == with).unwrap_or(0) as isize;
                let at = (at + delta).rem_euclid(all.len().max(1) as isize) as usize;
                Magic {
                    mode: MagicMode::Swap(all.get(at).copied().unwrap_or(with)),
                    ..m
                }
            }
            MagicMode::Resize | MagicMode::Idle => return,
        };
        self.magic = Some(next);
    }

    fn accept_magic(&mut self, m: Magic) {
        let target = self.magic_target();
        self.magic = None;
        match m.mode {
            MagicMode::Move => {
                if let Some(target) = target {
                    self.land_tab(m.from, m.tab, target);
                }
            }
            MagicMode::Swap(with) if self.ws.swap_tabs(m.tab, with) => {
                self.focus = Focus::Editor;
            }
            MagicMode::Swap(_) => self.info("One of the groups already shows that file"),
            MagicMode::Resize | MagicMode::Idle => {}
        }
    }

    fn cancel_magic(&mut self, m: Magic) {
        self.magic = None;
        let Some(before) = self.resize_undo.take() else {
            return;
        };
        // A group that closed meanwhile makes the old sizes useless.
        if m.mode == MagicMode::Resize && before.tree.panes() == self.ws.tree.panes() {
            self.ws.tree = before.tree;
            self.ws.left.size = before.left;
            self.ws.bottom.size = before.bottom;
        }
    }

    /// The tab `delta` places from `tab` in `pane`.
    fn next_tab_in(&self, pane: PaneId, tab: TabId, delta: isize) -> Option<TabId> {
        let tabs = &self.ws.pane(pane)?.tabs;
        let at = tabs.iter().position(|t| t.id == tab)?;
        tabs.get(at.checked_add_signed(delta)?).map(|t| t.id)
    }

    /// The tab on screen in `pane`, or its first one if that is `except`.
    fn shown_tab(&self, pane: PaneId, except: TabId) -> Option<TabId> {
        let p = self.ws.pane(pane)?;
        let mut tabs = p.active_tab().into_iter().chain(&p.tabs).map(|t| t.id);
        tabs.find(|t| *t != except)
    }

    /// One arrow while swapping: along the strip, then the next group.
    fn swap_step(&self, m: Magic, with: TabId, dir: Direction) -> TabId {
        let Some((pane, _)) = self.ws.tabs().find(|(_, t)| t.id == with) else {
            return with;
        };
        // The moving tab itself is stepped over.
        let along = |delta| {
            let next = self.next_tab_in(pane, with, delta)?;
            if next == m.tab {
                self.next_tab_in(pane, next, delta)
            } else {
                Some(next)
            }
        };
        let next = match dir {
            Direction::Left => along(-1),
            Direction::Right => along(1),
            Direction::Up | Direction::Down => None,
        };
        if let Some(next) = next {
            return next;
        }
        Workspace::neighbour_of(pane, dir, &self.frame.pane_rects())
            .and_then(|next| self.shown_tab(next, m.tab))
            .unwrap_or(with)
    }

    /// Drops the mode if its tab or target is gone (a program that ended).
    pub(crate) fn prepare_magic(&mut self) {
        let valid = |m: &Magic| {
            if m.mode == MagicMode::Idle {
                return self.ws.active_tab().is_none();
            }
            let tab = |p: &clycody_layout::Pane| p.tabs.iter().any(|t| t.id == m.tab);
            let other = match m.mode {
                MagicMode::Swap(with) => self.ws.tabs().any(|(_, t)| t.id == with),
                _ => true,
            };
            self.ws.pane(m.from).is_some_and(tab) && self.ws.pane(m.pane).is_some() && other
        };
        self.magic = self.magic.filter(valid);
        if self.magic.is_none() {
            self.resize_undo = None;
        }
    }

    /// Tabs of `pane` other than the one moving.
    fn magic_others(&self, m: Magic) -> Vec<TabId> {
        let tabs = self.ws.pane(m.pane).map_or(&[][..], |p| &p.tabs);
        tabs.iter().map(|t| t.id).filter(|t| *t != m.tab).collect()
    }

    /// One arrow: to that side of the group, then on to the next group.
    fn magic_step(&self, m: Magic, dir: Direction) -> Magic {
        // A group's only tab cannot split it.
        let splits = m.pane != m.from || !self.magic_others(m).is_empty();
        match m.spot {
            Spot::Side(side) if side == opposite(dir) => self.magic_into(m, m.pane),
            Spot::Side(side) if side != dir => Magic {
                spot: Spot::Side(dir),
                ..m
            },
            Spot::Strip(_) if splits => Magic {
                spot: Spot::Side(dir),
                ..m
            },
            _ => Workspace::neighbour_of(m.pane, dir, &self.frame.pane_rects())
                .map_or(m, |next| self.magic_into(m, next)),
        }
    }

    /// Among the tabs of `pane`: where it was, or after the last one.
    fn magic_into(&self, m: Magic, pane: PaneId) -> Magic {
        let m = Magic { pane, ..m };
        let index = self
            .magic_home(m)
            .unwrap_or_else(|| self.magic_others(m).len());
        Magic {
            spot: Spot::Strip(index),
            ..m
        }
    }

    /// Position of the moving tab, if `m` is over its own group.
    fn magic_home(&self, m: Magic) -> Option<usize> {
        let own = self.ws.pane(m.pane).filter(|p| p.id == m.from)?;
        own.tabs.iter().position(|t| t.id == m.tab)
    }

    fn magic_shift(&self, m: Magic, delta: isize) -> Magic {
        let Spot::Strip(index) = m.spot else {
            return m;
        };
        let places = self.magic_others(m).len() as isize + 1;
        let index = (index as isize + delta).rem_euclid(places) as usize;
        Magic {
            spot: Spot::Strip(index),
            ..m
        }
    }

    /// What Enter does to a tab being moved; `None` while it is where it was.
    pub fn magic_target(&self) -> Option<DropTarget> {
        let m = self.magic.filter(|m| m.mode == MagicMode::Move)?;
        let pane = m.pane;
        match m.spot {
            Spot::Side(dir) => Some(DropTarget::Split { pane, dir }),
            Spot::Strip(index) if self.magic_home(m) == Some(index) => None,
            Spot::Strip(index) => Some(DropTarget::Into { pane, index }),
        }
    }

    /// What to mark, for the current frame.
    pub fn magic_landing(&self) -> Option<Landing> {
        let m = self.magic?;
        let pane = match m.mode {
            MagicMode::Swap(with) => self.ws.tabs().find(|(_, t)| t.id == with)?.0,
            MagicMode::Idle => return None,
            _ => m.pane,
        };
        let pl = self.frame.pane(pane)?;
        let body = pl.rect.take_top(1).1;
        let plain = Landing {
            zone: body,
            changes: pane != m.from,
            caret: None,
        };
        let index = match self.magic_target() {
            None => return Some(plain),
            Some(DropTarget::Split { dir, .. }) => {
                return Some(Landing {
                    zone: half(body, dir),
                    changes: true,
                    caret: None,
                });
            }
            Some(DropTarget::Into { index, .. }) => index,
        };
        let others = self.magic_others(m);
        let slot = |t: &TabId| pl.tabs.iter().find(|s| s.tab == *t).map(|s| s.rect);
        let x = match others.get(index) {
            Some(next) => slot(next).map(|r| r.x),
            None => others.last().and_then(slot).map(Rect::right),
        };
        Some(Landing {
            caret: x.map(|x| (x.saturating_sub(1).max(pl.tab_bar.x), pl.tab_bar.y)),
            changes: true,
            ..plain
        })
    }

    /// Text on the outline.
    pub(crate) fn magic_title(&self, zone: Rect) -> Option<String> {
        let m = self.magic?;
        let name = |id: TabId| {
            let (_, tab) = self.ws.tabs().find(|(_, t)| t.id == id)?;
            Some(self.tab_info(tab.content).title.trim().to_string())
        };
        let own = name(m.tab)?;
        Some(match m.mode {
            MagicMode::Move => own,
            MagicMode::Swap(with) => format!("{own} ↔ {}", name(with)?),
            MagicMode::Resize => format!("{own}  {}×{}", zone.w, zone.h),
            MagicMode::Idle => return None,
        })
    }

    /// Status bar while a mode is on: its name, and the keys that fit `width`.
    pub(crate) fn magic_hint(&self, width: usize) -> Option<(&'static str, String)> {
        let (label, keys) = match self.magic?.mode {
            MagicMode::Move => (" Tab ", "←↑↓→ move  Tab order  Enter ok  Esc"),
            MagicMode::Swap(_) => (" Swap ", "←↑↓→ choose  Tab next  Enter swap  Esc cancel"),
            MagicMode::Idle => (" Magic ", "Esc cancel"),
            MagicMode::Resize => (" Size ", "←↑↓→ move border  = equal  Enter keep  Esc undo"),
        };
        if !matches!(self.magic?.mode, MagicMode::Move | MagicMode::Idle) {
            return Some((label, keys.into()));
        }
        let names = COMMANDS.iter().map(|(key, _, name)| match key {
            ' ' => format!("Space {name}"),
            key => format!("{} {name}", key.to_ascii_uppercase()),
        });
        let commands = names.collect::<Vec<_>>().join("  ");
        // The commands matter most; then as much of the rest as fits.
        let hints = [keys, "←↑↓→ move  Enter ok"].map(|k| format!("{k} │ {commands}"));
        let fits = |h: &String| h.chars().count() + label.len() < width;
        Some((label, hints.into_iter().find(fits).unwrap_or(commands)))
    }
}
