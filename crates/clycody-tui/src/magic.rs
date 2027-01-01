//! The magic key: one chord that outlines the active tab, then plain keys.
//!
//! Arrows pick a landing place, the same ones dragging with the mouse offers:
//! a half of a group (a new split) or another group. Nothing moves until
//! Enter. [`COMMANDS`] holds the other things the key can do.

use clycody_layout::{Action, Direction, Key, PaneId, Rect, TabId, Workspace};

use crate::app::App;
use crate::arrange::{DropTarget, half, opposite};
use crate::input::KeyInput;

/// Keys that run something else: key, action, and name on the status bar.
/// They work with Ctrl still held.
pub(crate) const COMMANDS: &[(char, Action, &str)] = &[('j', Action::DockToggleBottom, "panel")];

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
    pane: PaneId,
    spot: Spot,
}

/// What to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landing {
    /// What Enter does; `None` while the tab is where it already was.
    pub target: Option<DropTarget>,
    /// Area to outline.
    pub zone: Rect,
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
    /// Starts moving the active tab.
    pub(crate) fn start_magic(&mut self) {
        let pane = self.ws.focused_pane();
        let Some(tab) = pane.active_tab().map(|t| t.id) else {
            self.info("No tab to move");
            return;
        };
        self.magic = Some(Magic {
            from: pane.id,
            tab,
            pane: pane.id,
            spot: Spot::Strip(pane.active),
        });
        self.hover = None;
        self.completion = None;
        self.status = None;
    }

    /// Handles a key while the magic key is active. Returns `false`, with the
    /// mode over, for keys that mean nothing here: they do what they always do.
    pub(crate) fn magic_key(&mut self, key: KeyInput) -> bool {
        let Some(m) = self.magic else {
            return false;
        };
        let mods = key.chord.mods;
        let plain = !mods.alt && !mods.shift;
        if plain {
            if let Some(dir) = arrow(key.chord.key) {
                self.magic = Some(self.magic_step(m, dir));
                return true;
            }
        }
        match key.chord.key {
            Key::Tab if plain => self.magic = Some(self.magic_shift(m, 1)),
            Key::Tab | Key::BackTab if !mods.alt => self.magic = Some(self.magic_shift(m, -1)),
            Key::Esc => self.magic = None,
            Key::Enter => {
                let target = self.magic_landing().and_then(|l| l.target);
                self.magic = None;
                if let Some(target) = target {
                    self.land_tab(m.from, m.tab, target);
                }
            }
            Key::Char(c) if plain => {
                self.magic = None;
                let Some((_, action, _)) = COMMANDS.iter().find(|(k, ..)| *k == c) else {
                    return false;
                };
                self.run(*action);
            }
            _ => {
                self.magic = None;
                return false;
            }
        }
        true
    }

    /// Drops the mode if its tab or target is gone (a program that ended).
    pub(crate) fn prepare_magic(&mut self) {
        let valid = |m: &Magic| {
            let tab = |p: &clycody_layout::Pane| p.tabs.iter().any(|t| t.id == m.tab);
            self.ws.pane(m.from).is_some_and(tab) && self.ws.pane(m.pane).is_some()
        };
        self.magic = self.magic.filter(valid);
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

    /// Where the tab would land, for the current frame.
    pub fn magic_landing(&self) -> Option<Landing> {
        let m = self.magic?;
        let pl = self.frame.pane(m.pane)?;
        let body = pl.rect.take_top(1).1;
        let pane = m.pane;
        let index = match m.spot {
            Spot::Side(dir) => {
                return Some(Landing {
                    target: Some(DropTarget::Split { pane, dir }),
                    zone: half(body, dir),
                    caret: None,
                });
            }
            Spot::Strip(index) => index,
        };
        if self.magic_home(m) == Some(index) {
            return Some(Landing {
                target: None,
                zone: body,
                caret: None,
            });
        }
        let others = self.magic_others(m);
        let slot = |t: &TabId| pl.tabs.iter().find(|s| s.tab == *t).map(|s| s.rect);
        let x = match others.get(index) {
            Some(next) => slot(next).map(|r| r.x),
            None => others.last().and_then(slot).map(Rect::right),
        };
        let caret = x.map(|x| (x.saturating_sub(1).max(pl.tab_bar.x), pl.tab_bar.y));
        Some(Landing {
            target: Some(DropTarget::Into { pane, index }),
            zone: body,
            caret,
        })
    }

    /// Status-bar text while the mode is on.
    pub(crate) fn magic_hint(&self) -> Option<String> {
        self.magic?;
        let mut hint = String::from("←↑↓→ place   Tab order   Enter move   Esc cancel");
        for (key, _, name) in COMMANDS {
            hint.push_str(&format!("   {} {name}", key.to_ascii_uppercase()));
        }
        Some(hint)
    }
}
