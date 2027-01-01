//! Arranging the layout: moving tabs between groups (keyboard and mouse
//! drag-and-drop) and resizing splits and docks from the keyboard.

use std::time::{Duration, Instant};

use clycody_layout::frame;
use clycody_layout::{Axis, Direction, DockSide, HitTarget, PaneId, Rect, SplitNodeId, TabId};

use crate::app::{App, Focus};

/// Cells a resize key moves a vertical border.
const RESIZE_COLS: u16 = 2;
/// Rows a resize key moves a horizontal border.
const RESIZE_ROWS: u16 = 1;
/// How long a border stays highlighted after a resize key.
pub(crate) const HIGHLIGHT_TTL: Duration = Duration::from_millis(700);
/// Share of a pane, from each edge, that drops a tab into a new split.
const EDGE_ZONE: f32 = 0.25;

/// Where a dragged tab would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// Into `pane`'s tab strip at `index`.
    Into {
        /// Pane.
        pane: PaneId,
        /// Position in its tab list.
        index: usize,
    },
    /// Into a new pane split off `pane` on side `dir`.
    Split {
        /// Pane to split.
        pane: PaneId,
        /// Side of the new pane.
        dir: Direction,
    },
}

/// A tab being dragged with the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabDrag {
    /// Pane it comes from.
    pub pane: PaneId,
    /// The tab.
    pub tab: TabId,
    /// Where the button went down.
    origin: (u16, u16),
    /// The pointer moved far enough to count as a drag.
    pub active: bool,
    /// Pointer position.
    pub at: (u16, u16),
    /// Landing place under the pointer, and the area to highlight.
    pub drop: Option<(DropTarget, Rect)>,
}

/// A border to draw highlighted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Border {
    /// Split divider.
    Divider(SplitNodeId),
    /// Dock resize handle.
    Dock(DockSide),
}

pub(crate) fn opposite(dir: Direction) -> Direction {
    match dir {
        Direction::Left => Direction::Right,
        Direction::Right => Direction::Left,
        Direction::Up => Direction::Down,
        Direction::Down => Direction::Up,
    }
}

/// The half of `body` a new split on side `dir` would take.
pub(crate) fn half(body: Rect, dir: Direction) -> Rect {
    let (hw, hh) = (body.w / 2, body.h / 2);
    match dir {
        Direction::Left => Rect::new(body.x, body.y, hw, body.h),
        Direction::Right => Rect::new(body.x + body.w - hw, body.y, hw, body.h),
        Direction::Up => Rect::new(body.x, body.y, body.w, hh),
        Direction::Down => Rect::new(body.x, body.y + body.h - hh, body.w, hh),
    }
}

impl App {
    /// Border to highlight this frame (being dragged or just resized).
    pub fn highlighted_border(&self) -> Option<Border> {
        if let Some(b) = self.dragged_border() {
            return Some(b);
        }
        self.border_flash
            .filter(|(_, at)| at.elapsed() < HIGHLIGHT_TTL)
            .map(|(b, _)| b)
    }

    fn flash(&mut self, b: Border) {
        self.border_flash = Some((b, Instant::now()));
    }

    // ----- keyboard -------------------------------------------------------

    /// Moves the active tab to the group in `dir`, or into a new split on
    /// that side when there is none.
    pub(crate) fn move_tab_dir(&mut self, dir: Direction) {
        let from = self.ws.focused();
        let Some(tab) = self.ws.active_tab().map(|t| t.id) else {
            return;
        };
        let rects = self.frame.pane_rects();
        let moved = match self.ws.neighbour(dir, &rects) {
            Some(to) => {
                let at = self.ws.pane(to).map_or(0, |p| p.active + 1);
                self.ws.move_tab(from, tab, to, at).is_some()
            }
            None => self.ws.move_tab_to_split(from, tab, from, dir).is_some(),
        };
        if moved {
            self.focus = Focus::Editor;
        } else {
            self.info("It is the only tab of this group");
        }
    }

    /// Moves the active tab `delta` places within its group.
    pub(crate) fn reorder_tab(&mut self, delta: isize) {
        let pane = self.ws.focused_pane();
        let (Some(tab), n) = (pane.active_tab().map(|t| t.id), pane.tabs.len()) else {
            return;
        };
        let to = (pane.active as isize + delta).clamp(0, n as isize - 1) as usize;
        let id = pane.id;
        self.ws.move_tab(id, tab, id, to);
    }

    /// Pushes the border nearest the focus in `dir`: the focused group's own
    /// border on that side, else its other one, else a dock's.
    pub(crate) fn resize_dir(&mut self, dir: Direction) {
        let sideways = matches!(dir, Direction::Left | Direction::Right);
        match self.focus {
            Focus::Explorer if sideways => return self.resize_dock(DockSide::Left, dir),
            Focus::Panel if !sideways => return self.resize_dock(DockSide::Bottom, dir),
            _ => {}
        }
        let pane = self.ws.focused();
        let node = self
            .ws
            .tree
            .divider_beside(pane, dir)
            .or_else(|| self.ws.tree.divider_beside(pane, opposite(dir)));
        let divider = node.and_then(|n| self.frame.dividers.iter().find(|d| d.node == n).copied());
        if let (Some(d), Some(ratio)) = (divider, node.and_then(|n| self.ws.tree.ratio(n))) {
            let (len, step) = match d.axis {
                Axis::Vertical => (d.span.w, RESIZE_COLS),
                Axis::Horizontal => (d.span.h, RESIZE_ROWS),
            };
            let delta = f32::from(step) / f32::from(len.saturating_sub(1).max(1));
            let grow = matches!(dir, Direction::Right | Direction::Down);
            self.ws
                .tree
                .set_ratio(d.node, if grow { ratio + delta } else { ratio - delta });
            self.flash(Border::Divider(d.node));
            return;
        }
        if sideways && self.ws.left.open {
            self.resize_dock(DockSide::Left, dir);
        } else if !sideways && self.ws.bottom.open {
            self.resize_dock(DockSide::Bottom, dir);
        } else {
            self.info("No border to move that way");
        }
    }

    fn resize_dock(&mut self, side: DockSide, dir: Direction) {
        let area = self.frame.area;
        let min_w = self.layout_cfg.min_pane_width;
        let min_h = self.layout_cfg.min_pane_height;
        match side {
            DockSide::Left => {
                let size = self.ws.left.size;
                let size = match dir {
                    Direction::Right => size + RESIZE_COLS,
                    _ => size.saturating_sub(RESIZE_COLS),
                };
                self.ws.left.size = frame::clamp_dock(size, area.w, min_w);
            }
            DockSide::Bottom => {
                let size = self.ws.bottom.size;
                let size = match dir {
                    Direction::Up => size + RESIZE_ROWS,
                    _ => size.saturating_sub(RESIZE_ROWS),
                };
                self.ws.bottom.size = frame::clamp_dock(size, area.h.saturating_sub(1), min_h);
            }
        }
        self.flash(Border::Dock(side));
    }

    /// Back to 50/50 splits.
    pub(crate) fn equalize(&mut self) {
        self.ws.tree.equalize();
    }

    // ----- mouse ----------------------------------------------------------

    /// A press on a tab may start a drag.
    pub(crate) fn press_tab(&mut self, pane: PaneId, tab: TabId, col: u16, row: u16) {
        self.tab_drag = Some(TabDrag {
            pane,
            tab,
            origin: (col, row),
            active: false,
            at: (col, row),
            drop: None,
        });
    }

    /// Pointer moved with a tab held.
    pub(crate) fn drag_tab(&mut self, col: u16, row: u16) {
        let Some(mut d) = self.tab_drag else {
            return;
        };
        let (ox, oy) = d.origin;
        d.active |= col.abs_diff(ox) >= 2 || row != oy;
        d.at = (col, row);
        d.drop = if d.active {
            self.drop_target(&d, col, row)
        } else {
            None
        };
        self.tab_drag = Some(d);
    }

    /// Button released: drop the tab where it is.
    pub(crate) fn drop_tab(&mut self) {
        let Some(d) = self.tab_drag.take() else {
            return;
        };
        if let Some((target, _)) = d.drop {
            self.land_tab(d.pane, d.tab, target);
        }
    }

    /// Puts `tab` of pane `from` where it was dropped.
    pub(crate) fn land_tab(&mut self, from: PaneId, tab: TabId, target: DropTarget) {
        match target {
            DropTarget::Into { pane, index } => {
                self.ws.move_tab(from, tab, pane, index);
            }
            DropTarget::Split { pane, dir } => {
                self.ws.move_tab_to_split(from, tab, pane, dir);
            }
        }
        self.focus = Focus::Editor;
    }

    /// Cancels a tab drag (Esc). Returns whether one was going on.
    pub(crate) fn cancel_tab_drag(&mut self) -> bool {
        self.tab_drag.take().is_some_and(|d| d.active)
    }

    fn drop_target(&self, d: &TabDrag, col: u16, row: u16) -> Option<(DropTarget, Rect)> {
        let hit = self.frame.hits.hit(col, row)?;
        match hit.target {
            HitTarget::Tab { pane, .. }
            | HitTarget::TabClose { pane, .. }
            | HitTarget::TabScroll { pane, .. }
            | HitTarget::TabBar { pane } => {
                let pl = self.frame.pane(pane)?;
                let p = self.ws.pane(pane)?;
                // Before the first slot whose middle is right of the pointer.
                let slot = pl.tabs.iter().find(|s| s.rect.x + s.rect.w / 2 > col);
                let place = |s: &frame::TabSlot| p.tabs.iter().position(|t| t.id == s.tab);
                // Past the last one shown, there may be more out of view.
                let mut index = match slot {
                    Some(s) => place(s),
                    None => pl.tabs.last().and_then(place).map(|i| i + 1),
                }
                .unwrap_or(p.tabs.len());
                let x = slot.map_or_else(
                    || pl.tabs.last().map_or(pl.tab_bar.x, |s| s.rect.right()),
                    |s| s.rect.x,
                );
                if pane == d.pane {
                    // Removing the tab first shifts later positions.
                    let from = p.tabs.iter().position(|t| t.id == d.tab)?;
                    if index > from {
                        index -= 1;
                    }
                }
                let caret = Rect::new(x.saturating_sub(1).max(pl.tab_bar.x), pl.tab_bar.y, 1, 1);
                Some((DropTarget::Into { pane, index }, caret))
            }
            // The minimap and scrollbars are part of their pane here.
            HitTarget::EditorBody { .. } | HitTarget::Slider(_) => {
                let pl = self
                    .frame
                    .panes
                    .iter()
                    .find(|p| p.rect.contains(col, row))?;
                let (pane, body) = (pl.pane, pl.rect.take_top(1).1);
                let fx = f32::from(col - body.x) / f32::from(body.w.max(1));
                let fy = f32::from(row - body.y) / f32::from(body.h.max(1));
                let edges = [
                    (fx, Direction::Left),
                    (1.0 - fx, Direction::Right),
                    (fy, Direction::Up),
                    (1.0 - fy, Direction::Down),
                ];
                let (dist, dir) = edges
                    .into_iter()
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .expect("four edges");
                let alone = self.ws.pane(d.pane)?.tabs.len() == 1;
                if dist < EDGE_ZONE && !(alone && pane == d.pane) {
                    return Some((DropTarget::Split { pane, dir }, half(body, dir)));
                }
                if pane == d.pane {
                    return None;
                }
                let index = self.ws.pane(pane)?.tabs.len();
                Some((DropTarget::Into { pane, index }, body))
            }
            _ => None,
        }
    }
}
