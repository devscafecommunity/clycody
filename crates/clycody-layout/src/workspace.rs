//! Panes, tabs, docks and focus: the editable layout state.

use std::collections::BTreeMap;

use clycody_core::DocId;

use crate::geom::Rect;
use crate::tree::{Axis, Direction, SplitTree};

/// Pane identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

/// Tab identifier (unique across panes; each tab owns its own view state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

/// What a tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabContent {
    /// A text document.
    Document(DocId),
    /// Rendered Markdown preview of a document.
    Preview(DocId),
    /// A running terminal or agent, by session number. It has one screen, so
    /// it is in one tab only.
    Session(u64),
    /// The list of agents to start.
    Agents,
    /// Changes of the Git repository.
    Git,
    /// Search in the workspace.
    Search,
    /// Servers and tunnels.
    Tunnels,
    /// Docker containers, images and volumes.
    Docker,
    /// Databases.
    Databases,
}

impl TabContent {
    /// The document shown, whatever the presentation.
    pub fn doc(self) -> Option<DocId> {
        match self {
            Self::Document(d) | Self::Preview(d) => Some(d),
            Self::Session(_)
            | Self::Agents
            | Self::Git
            | Self::Search
            | Self::Tunnels
            | Self::Docker
            | Self::Databases => None,
        }
    }
}

/// A tab inside a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Identifier.
    pub id: TabId,
    /// Content.
    pub content: TabContent,
}

/// A tiling leaf with its tab strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pane {
    /// Identifier.
    pub id: PaneId,
    /// Tabs, left to right.
    pub tabs: Vec<Tab>,
    /// Index of the active tab (meaningless when `tabs` is empty).
    pub active: usize,
    /// Where its tab strip is scrolled to.
    pub strip: Strip,
}

/// Scroll position of a tab strip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Strip {
    /// Index of the first tab shown.
    pub first: usize,
    /// Active tab, its index, and the width of the strip when it was last laid
    /// out. Once one changes, the active tab is brought into view.
    pub seen: Option<(TabId, usize, u16)>,
}

impl Pane {
    /// Active tab, if any.
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
}

/// Edge docks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockSide {
    /// File explorer.
    Left,
    /// Problems / agent / terminal.
    Bottom,
}

/// State of one dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    /// Visible?
    pub open: bool,
    /// Width (left) or height (bottom) in cells, including the handle.
    pub size: u16,
}

/// The whole editable layout: split tree, panes, docks and focus.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// Split tree of panes.
    pub tree: SplitTree,
    panes: BTreeMap<PaneId, Pane>,
    focused: PaneId,
    /// Left dock.
    pub left: Dock,
    /// Bottom dock.
    pub bottom: Dock,
    zoom: Option<Zoom>,
    next_pane: u64,
    next_tab: u64,
}

/// A pane that has the whole screen, and the docks to bring back after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Zoom {
    pane: PaneId,
    left: bool,
    bottom: bool,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    /// One empty pane, explorer open, bottom dock closed.
    pub fn new() -> Self {
        let first = PaneId(1);
        let mut panes = BTreeMap::new();
        panes.insert(
            first,
            Pane {
                id: first,
                tabs: Vec::new(),
                active: 0,
                strip: Strip::default(),
            },
        );
        Self {
            tree: SplitTree::new(first),
            panes,
            focused: first,
            left: Dock {
                open: true,
                size: 28,
            },
            bottom: Dock {
                open: false,
                size: 10,
            },
            zoom: None,
            next_pane: 2,
            next_tab: 1,
        }
    }

    /// Focused pane id.
    pub fn focused(&self) -> PaneId {
        self.focused
    }

    /// Focuses `pane` if it exists.
    pub fn focus(&mut self, pane: PaneId) -> bool {
        let ok = self.panes.contains_key(&pane);
        if ok {
            self.focused = pane;
        }
        ok
    }

    /// Pane by id.
    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.get(&id)
    }

    /// Keeps the scroll position `strip` of the tabs of `id`.
    pub fn set_strip(&mut self, id: PaneId, strip: Strip) {
        if let Some(p) = self.panes.get_mut(&id) {
            p.strip = strip;
        }
    }

    /// Scrolls the tabs of `id` by `n`, without changing the active one.
    pub fn scroll_tabs(&mut self, id: PaneId, n: isize) {
        if let Some(p) = self.panes.get_mut(&id) {
            p.strip.first = p.strip.first.saturating_add_signed(n);
        }
    }

    /// Focused pane.
    pub fn focused_pane(&self) -> &Pane {
        &self.panes[&self.focused]
    }

    /// Active tab of the focused pane.
    pub fn active_tab(&self) -> Option<&Tab> {
        self.focused_pane().active_tab()
    }

    /// All panes in tree order.
    pub fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.tree
            .panes()
            .into_iter()
            .filter_map(|id| self.panes.get(&id))
    }

    /// Every tab in every pane, with its pane.
    pub fn tabs(&self) -> impl Iterator<Item = (PaneId, &Tab)> {
        self.panes
            .values()
            .flat_map(|p| p.tabs.iter().map(move |t| (p.id, t)))
    }

    /// First tab showing `content` in `pane`.
    pub fn find_in_pane(&self, pane: PaneId, content: TabContent) -> Option<TabId> {
        self.panes
            .get(&pane)?
            .tabs
            .iter()
            .find(|t| t.content == content)
            .map(|t| t.id)
    }

    /// Opens `content` in `pane` (re-activating an existing tab) and focuses it.
    pub fn open(&mut self, pane: PaneId, content: TabContent) -> Option<TabId> {
        if let Some(id) = self.find_in_pane(pane, content) {
            self.activate(pane, id);
            return Some(id);
        }
        let id = TabId(self.next_tab);
        let p = self.panes.get_mut(&pane)?;
        self.next_tab += 1;
        let at = if p.tabs.is_empty() { 0 } else { p.active + 1 };
        p.tabs.insert(at, Tab { id, content });
        p.active = at;
        self.focused = pane;
        Some(id)
    }

    /// Activates tab `tab` of `pane` and focuses the pane.
    pub fn activate(&mut self, pane: PaneId, tab: TabId) -> bool {
        let Some(p) = self.panes.get_mut(&pane) else {
            return false;
        };
        let Some(i) = p.tabs.iter().position(|t| t.id == tab) else {
            return false;
        };
        p.active = i;
        self.focused = pane;
        true
    }

    /// Cycles the focused pane's active tab by `delta`.
    pub fn cycle_tab(&mut self, delta: isize) {
        let p = self
            .panes
            .get_mut(&self.focused)
            .expect("focused pane exists");
        if !p.tabs.is_empty() {
            let n = p.tabs.len() as isize;
            p.active = (p.active as isize + delta).rem_euclid(n) as usize;
        }
    }

    /// Closes `tab` in `pane`. An emptied pane is removed unless it is the last one.
    pub fn close(&mut self, pane: PaneId, tab: TabId) -> Option<Tab> {
        let p = self.panes.get_mut(&pane)?;
        let i = p.tabs.iter().position(|t| t.id == tab)?;
        let removed = p.tabs.remove(i);
        if i < p.active || (p.active == p.tabs.len() && p.active > 0) {
            p.active -= 1;
        }
        if p.tabs.is_empty() {
            self.remove_pane(pane);
        }
        Some(removed)
    }

    /// Removes a pane from the tree (not the last one); focus moves to a neighbour.
    pub fn remove_pane(&mut self, pane: PaneId) -> bool {
        let order = self.tree.panes();
        if order.len() <= 1 || !self.tree.remove(pane) {
            return false;
        }
        self.panes.remove(&pane);
        if self.focused == pane {
            let idx = order.iter().position(|p| *p == pane).unwrap_or(0);
            let remaining = self.tree.panes();
            self.focused = remaining[idx.min(remaining.len() - 1)];
        }
        true
    }

    /// Replaces what `tab` shows, in place.
    pub fn set_content(&mut self, tab: TabId, content: TabContent) -> bool {
        let mut tabs = self.panes.values_mut().flat_map(|p| p.tabs.iter_mut());
        match tabs.find(|t| t.id == tab) {
            Some(t) => {
                t.content = content;
                true
            }
            None => false,
        }
    }

    /// Splits the focused pane; the new pane shows the same content as the
    /// active tab and receives focus. It is empty if there is no tab, or if
    /// it is a tool there is only one of.
    pub fn split_focused(&mut self, axis: Axis) -> PaneId {
        let new = PaneId(self.next_pane);
        self.next_pane += 1;
        self.tree.split(self.focused, axis, new);
        self.panes.insert(
            new,
            Pane {
                id: new,
                tabs: Vec::new(),
                active: 0,
                strip: Strip::default(),
            },
        );
        let once = |c: &TabContent| {
            matches!(
                c,
                TabContent::Session(_)
                    | TabContent::Git
                    | TabContent::Search
                    | TabContent::Tunnels
                    | TabContent::Docker
                    | TabContent::Databases
            )
        };
        let content = self.active_tab().map(|t| t.content).filter(|c| !once(c));
        self.focused = new;
        if let Some(c) = content {
            self.open(new, c);
        }
        new
    }

    /// Moves `tab` from `from` to `to` at `index` (end if past it); within
    /// one pane this reorders. If `to` already shows the same content, that
    /// tab is activated and the moved one closed. An emptied source pane is
    /// removed. Returns the tab now showing the content, focused.
    pub fn move_tab(
        &mut self,
        from: PaneId,
        tab: TabId,
        to: PaneId,
        index: usize,
    ) -> Option<TabId> {
        if !self.panes.contains_key(&to) {
            return None;
        }
        let src = self.panes.get_mut(&from)?;
        let i = src.tabs.iter().position(|t| t.id == tab)?;
        if from == to {
            let moved = src.tabs.remove(i);
            let at = index.min(src.tabs.len());
            src.tabs.insert(at, moved);
            src.active = at;
            self.focused = to;
            return Some(tab);
        }
        let moved = src.tabs[i].clone();
        if let Some(existing) = self.find_in_pane(to, moved.content) {
            self.close(from, tab);
            self.activate(to, existing);
            return Some(existing);
        }
        self.close(from, tab);
        let dst = self.panes.get_mut(&to)?;
        let at = index.min(dst.tabs.len());
        dst.tabs.insert(at, moved);
        dst.active = at;
        self.focused = to;
        Some(tab)
    }

    /// Moves `tab` into a new pane split off `target` on side `dir`. Refused
    /// when it would leave its own pane empty to split that same pane.
    pub fn move_tab_to_split(
        &mut self,
        from: PaneId,
        tab: TabId,
        target: PaneId,
        dir: Direction,
    ) -> Option<PaneId> {
        let alone = self.panes.get(&from)?.tabs.len() == 1;
        if (alone && from == target) || !self.panes.contains_key(&target) {
            return None;
        }
        self.panes.get(&from)?.tabs.iter().find(|t| t.id == tab)?;
        let new = self.split_off(target, dir)?;
        self.move_tab(from, tab, new, 0)?;
        Some(new)
    }

    /// Adds an empty pane on side `dir` of `target`. The focus stays.
    pub fn split_off(&mut self, target: PaneId, dir: Direction) -> Option<PaneId> {
        if !self.panes.contains_key(&target) {
            return None;
        }
        let new = PaneId(self.next_pane);
        self.next_pane += 1;
        let (axis, before) = match dir {
            Direction::Left => (Axis::Vertical, true),
            Direction::Right => (Axis::Vertical, false),
            Direction::Up => (Axis::Horizontal, true),
            Direction::Down => (Axis::Horizontal, false),
        };
        self.tree.split_at(target, axis, new, before);
        self.panes.insert(
            new,
            Pane {
                id: new,
                tabs: Vec::new(),
                active: 0,
                strip: Strip::default(),
            },
        );
        Some(new)
    }

    /// Moves focus to the nearest pane in `dir`, given this frame's pane rects.
    pub fn focus_direction(&mut self, dir: Direction, rects: &[(PaneId, Rect)]) -> bool {
        match self.neighbour(dir, rects) {
            Some(p) => {
                self.focused = p;
                true
            }
            None => false,
        }
    }

    /// Nearest pane in `dir` from the focused one, given this frame's pane rects.
    pub fn neighbour(&self, dir: Direction, rects: &[(PaneId, Rect)]) -> Option<PaneId> {
        Self::neighbour_of(self.focused, dir, rects)
    }

    /// The pane nearest `from` in `dir`.
    pub fn neighbour_of(from: PaneId, dir: Direction, rects: &[(PaneId, Rect)]) -> Option<PaneId> {
        let &(_, cur) = rects.iter().find(|(p, _)| *p == from)?;
        let (cx, cy) = (
            cur.x as i32 * 2 + cur.w as i32,
            cur.y as i32 * 2 + cur.h as i32,
        );
        let best = rects
            .iter()
            .filter(|(p, r)| {
                *p != from
                    && match dir {
                        Direction::Left => r.right() <= cur.x,
                        Direction::Right => r.x >= cur.right(),
                        Direction::Up => r.bottom() <= cur.y,
                        Direction::Down => r.y >= cur.bottom(),
                    }
            })
            .min_by_key(|(_, r)| {
                let (x, y) = (r.x as i32 * 2 + r.w as i32, r.y as i32 * 2 + r.h as i32);
                let (along, across) = match dir {
                    Direction::Left | Direction::Right => ((x - cx).abs(), (y - cy).abs()),
                    Direction::Up | Direction::Down => ((y - cy).abs(), (x - cx).abs()),
                };
                (along + across * 2, along)
            });
        best.map(|&(p, _)| p)
    }

    /// The pane that has the whole screen.
    pub fn zoomed(&self) -> Option<PaneId> {
        self.zoom.map(|z| z.pane)
    }

    /// Gives the focused pane the whole screen, or puts everything back.
    pub fn toggle_zoom(&mut self) {
        if self.zoom.is_some() {
            return self.unzoom();
        }
        self.zoom = Some(Zoom {
            pane: self.focused,
            left: std::mem::take(&mut self.left.open),
            bottom: std::mem::take(&mut self.bottom.open),
        });
    }

    /// Shows every pane again, and the docks that were open.
    pub fn unzoom(&mut self) {
        if let Some(z) = self.zoom.take() {
            self.left.open |= z.left;
            self.bottom.open |= z.bottom;
        }
    }

    /// Ends the zoom when the focus went to another pane or a dock opened.
    pub fn sync_zoom(&mut self) {
        let other = |z: Zoom| z.pane != self.focused || self.left.open || self.bottom.open;
        if self.zoom.is_some_and(other) {
            self.unzoom();
        }
    }

    /// Exchanges the places of two tabs, of one pane or two, and focuses
    /// `tab`. Refused if a pane would show the same content twice.
    pub fn swap_tabs(&mut self, tab: TabId, with: TabId) -> bool {
        let place = |id: TabId| {
            self.panes.values().find_map(|p| {
                let i = p.tabs.iter().position(|t| t.id == id)?;
                Some((p.id, i))
            })
        };
        let (Some((pa, ia)), Some((pb, ib))) = (place(tab), place(with)) else {
            return false;
        };
        let (a, b) = (
            self.panes[&pa].tabs[ia].clone(),
            self.panes[&pb].tabs[ib].clone(),
        );
        let twice = |pane: PaneId, new: &Tab, old: &Tab| {
            let mut tabs = self.panes[&pane].tabs.iter();
            tabs.any(|t| t.id != old.id && t.content == new.content)
        };
        if pa != pb && (twice(pb, &a, &b) || twice(pa, &b, &a)) {
            return false;
        }
        for (pane, i, new) in [(pa, ia, b), (pb, ib, a)] {
            if let Some(p) = self.panes.get_mut(&pane) {
                p.tabs[i] = new;
            }
        }
        self.activate(pb, tab)
    }

    /// Dock by side.
    pub fn dock_mut(&mut self, side: DockSide) -> &mut Dock {
        match side {
            DockSide::Left => &mut self.left,
            DockSide::Bottom => &mut self.bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_tabs_within_and_between_panes() {
        let mut ws = Workspace::new();
        let doc = |n| TabContent::Document(DocId(n));
        let left = ws.focused();
        let a = ws.open(left, doc(1)).unwrap();
        let b = ws.open(left, doc(2)).unwrap();
        let c = ws.open(left, doc(3)).unwrap();
        let ids = |ws: &Workspace, p| -> Vec<TabId> {
            ws.pane(p).unwrap().tabs.iter().map(|t| t.id).collect()
        };
        assert!(ws.swap_tabs(c, a));
        assert_eq!(ids(&ws, left), [c, b, a]);
        assert_eq!(ws.active_tab().unwrap().id, c);
        let right = ws
            .move_tab_to_split(left, c, left, Direction::Right)
            .unwrap();
        assert!(ws.swap_tabs(c, a));
        assert_eq!((ids(&ws, left), ids(&ws, right)), (vec![b, c], vec![a]));
        assert_eq!((ws.focused(), ws.active_tab().unwrap().id), (left, c));
        // Document 2 is already on the left.
        let b2 = ws.open(right, doc(2)).unwrap();
        assert!(!ws.swap_tabs(c, b2));
        assert!(ws.swap_tabs(b, b2), "the same document in both places");
        assert!(!ws.swap_tabs(c, TabId(99)));
    }

    #[test]
    fn zoom_ends_with_the_focus_or_a_dock() {
        let mut ws = Workspace::new();
        ws.bottom.open = true;
        ws.left.open = false;
        let first = ws.focused();
        ws.toggle_zoom();
        ws.sync_zoom();
        assert_eq!(ws.zoomed(), Some(first));
        assert!(!ws.bottom.open);
        ws.toggle_zoom();
        assert!(ws.zoomed().is_none() && ws.bottom.open && !ws.left.open);
        ws.toggle_zoom();
        ws.left.open = true;
        ws.sync_zoom();
        assert!(ws.zoomed().is_none() && ws.bottom.open && ws.left.open);
        ws.toggle_zoom();
        ws.split_focused(Axis::Vertical);
        ws.sync_zoom();
        assert!(ws.zoomed().is_none());
    }

    #[test]
    fn moving_tabs_between_panes() {
        let mut ws = Workspace::new();
        let a = ws.focused();
        let t1 = ws.open(a, doc(1)).unwrap();
        let t2 = ws.open(a, doc(2)).unwrap();
        let t3 = ws.open(a, doc(3)).unwrap();
        // Reorder: t3 to the front.
        assert_eq!(ws.move_tab(a, t3, a, 0), Some(t3));
        let ids = |ws: &Workspace, p| {
            ws.pane(p)
                .unwrap()
                .tabs
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&ws, a), vec![t3, t1, t2]);
        assert_eq!(ws.active_tab().unwrap().id, t3);
        // Into a new pane on the left of `a`.
        let b = ws.move_tab_to_split(a, t2, a, Direction::Left).unwrap();
        assert_eq!(ws.tree.panes(), vec![b, a]);
        assert_eq!(ids(&ws, b), vec![t2]);
        assert_eq!(ws.focused(), b);
        // The last tab of a pane cannot split its own pane.
        assert!(ws.move_tab_to_split(b, t2, b, Direction::Right).is_none());
        // Moving it into `a` empties and removes `b`.
        assert_eq!(ws.move_tab(b, t2, a, 1), Some(t2));
        assert!(ws.pane(b).is_none());
        assert_eq!(ids(&ws, a), vec![t3, t2, t1]);
        // Same content already there: the existing tab wins.
        let c = ws.move_tab_to_split(a, t1, a, Direction::Down).unwrap();
        let dup = ws.open(c, doc(3)).unwrap();
        assert_eq!(ws.move_tab(c, dup, a, 0), Some(t3));
        assert_eq!(ids(&ws, c), vec![t1]);
        assert_eq!(ws.active_tab().unwrap().id, t3);
        assert!(ws.move_tab(a, TabId(99), c, 0).is_none());
    }

    fn doc(n: u64) -> TabContent {
        TabContent::Document(DocId(n))
    }

    #[test]
    fn open_reuses_and_inserts_after_active() {
        let mut ws = Workspace::new();
        let p = ws.focused();
        let a = ws.open(p, doc(1)).unwrap();
        let b = ws.open(p, doc(2)).unwrap();
        ws.activate(p, a);
        let c = ws.open(p, doc(3)).unwrap();
        let order: Vec<_> = ws.focused_pane().tabs.iter().map(|t| t.id).collect();
        assert_eq!(order, vec![a, c, b]);
        assert_eq!(ws.open(p, doc(2)), Some(b));
        assert_eq!(ws.active_tab().unwrap().id, b);
        assert!(ws.open(PaneId(99), doc(1)).is_none());
        assert!(!ws.activate(p, TabId(99)));
        assert_eq!(ws.find_in_pane(p, doc(3)), Some(c));
    }

    #[test]
    fn cycle_and_close_adjust_active() {
        let mut ws = Workspace::new();
        let p = ws.focused();
        ws.cycle_tab(1); // no tabs: no panic
        let ids: Vec<_> = (1..=3).map(|n| ws.open(p, doc(n)).unwrap()).collect();
        ws.cycle_tab(1);
        assert_eq!(ws.active_tab().unwrap().id, ids[0]);
        ws.cycle_tab(-1);
        assert_eq!(ws.active_tab().unwrap().id, ids[2]);
        ws.close(p, ids[2]);
        assert_eq!(ws.active_tab().unwrap().id, ids[1]);
        ws.activate(p, ids[1]);
        ws.close(p, ids[0]);
        assert_eq!(ws.active_tab().unwrap().id, ids[1]);
        ws.close(p, ids[1]);
        assert!(ws.active_tab().is_none(), "last pane survives empty");
        assert!(ws.close(p, ids[1]).is_none());
        assert_eq!(ws.tabs().count(), 0);
    }

    #[test]
    fn split_duplicates_active_and_close_collapses() {
        let mut ws = Workspace::new();
        let p1 = ws.focused();
        ws.open(p1, doc(1));
        let p2 = ws.split_focused(Axis::Vertical);
        assert_eq!(ws.focused(), p2);
        assert_eq!(ws.active_tab().unwrap().content, doc(1));
        assert_eq!(ws.panes().count(), 2);
        let t = ws.active_tab().unwrap().id;
        ws.close(p2, t);
        assert_eq!(ws.panes().count(), 1);
        assert_eq!(ws.focused(), p1);
        assert!(!ws.remove_pane(p1));
        assert!(!ws.focus(p2));
        let empty = ws.split_focused(Axis::Horizontal);
        assert_eq!(ws.pane(empty).unwrap().tabs.len(), 1);
    }

    #[test]
    fn sessions_live_in_one_tab() {
        let mut ws = Workspace::new();
        let a = ws.focused();
        let t = ws.open(a, TabContent::Agents).unwrap();
        assert!(ws.set_content(t, TabContent::Session(7)));
        assert!(!ws.set_content(TabId(99), TabContent::Agents));
        assert_eq!(ws.active_tab().unwrap().content, TabContent::Session(7));
        let b = ws.split_focused(Axis::Vertical);
        assert!(ws.pane(b).unwrap().tabs.is_empty(), "not duplicated");
        let c = ws.split_off(a, Direction::Up).unwrap();
        assert_eq!(ws.tree.panes(), vec![c, a, b]);
        assert_eq!(ws.focused(), b);
        assert!(ws.split_off(PaneId(99), Direction::Up).is_none());
    }

    #[test]
    fn directional_focus() {
        let mut ws = Workspace::new();
        let p1 = ws.focused();
        let p2 = ws.split_focused(Axis::Vertical);
        let p3 = ws.split_focused(Axis::Horizontal);
        let rects = ws.tree.layout(Rect::new(0, 0, 81, 21), 1, 1).panes;
        assert!(ws.focus_direction(Direction::Left, &rects));
        assert_eq!(ws.focused(), p1);
        assert!(!ws.focus_direction(Direction::Left, &rects));
        assert!(ws.focus_direction(Direction::Right, &rects));
        assert_eq!(
            ws.focused(),
            p2,
            "top-right is closest to the left pane centre (tie → first)"
        );
        assert!(ws.focus_direction(Direction::Down, &rects));
        assert_eq!(ws.focused(), p3);
        assert!(ws.focus_direction(Direction::Up, &rects));
        assert_eq!(ws.focused(), p2);
        assert!(!ws.focus_direction(Direction::Up, &[]));
        ws.dock_mut(DockSide::Bottom).open = true;
        assert!(ws.bottom.open);
        ws.dock_mut(DockSide::Left).size = 5;
        assert_eq!(ws.left.size, 5);
    }
}
