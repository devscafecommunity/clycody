//! The layout pass: workspace + terminal size → rectangles + hit map.

use unicode_width::UnicodeWidthStr;

use crate::geom::Rect;
use crate::hit::{HitMap, HitTarget};
use crate::tree::Divider;
use crate::workspace::{DockSide, PaneId, Tab, TabId, Workspace};

/// Size limits for the layout pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutConfig {
    /// Minimum pane width in columns.
    pub min_pane_width: u16,
    /// Minimum pane height in rows (including the tab strip).
    pub min_pane_height: u16,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            min_pane_width: 20,
            min_pane_height: 4,
        }
    }
}

/// Label data for a tab, supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    /// Title shown in the strip.
    pub title: String,
    /// Unsaved changes.
    pub dirty: bool,
}

/// A tab as placed in a strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSlot {
    /// Tab.
    pub tab: TabId,
    /// Whole label.
    pub rect: Rect,
    /// The close/dirty marker cell.
    pub close: Rect,
    /// Text to draw (`" title ● "` or `" title × "`), exactly `rect.w` wide.
    pub label: String,
    /// Active tab of its pane.
    pub active: bool,
}

/// A laid-out pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneLayout {
    /// Pane.
    pub pane: PaneId,
    /// Whole pane.
    pub rect: Rect,
    /// Tab strip (first row).
    pub tab_bar: Rect,
    /// Editor area below the strip.
    pub body: Rect,
    /// Visible tabs.
    pub tabs: Vec<TabSlot>,
    /// Has keyboard focus.
    pub focused: bool,
}

/// Everything the renderer and mouse handler need for one frame.
#[derive(Debug, Clone, Default)]
pub struct FrameLayout {
    /// Full terminal.
    pub area: Rect,
    /// Bottom status line.
    pub status: Rect,
    /// Left dock content.
    pub left_dock: Option<Rect>,
    /// Left dock resize handle (its right border).
    pub left_handle: Option<Rect>,
    /// Bottom dock content.
    pub bottom_dock: Option<Rect>,
    /// Bottom dock resize handle (its top border).
    pub bottom_handle: Option<Rect>,
    /// Area given to the split tree.
    pub editor: Rect,
    /// Panes.
    pub panes: Vec<PaneLayout>,
    /// Split dividers.
    pub dividers: Vec<Divider>,
    /// Rectangles of every pane as if none had the whole screen.
    rects: Vec<(PaneId, Rect)>,
    /// Hit targets.
    pub hits: HitMap,
}

impl FrameLayout {
    /// Layout of `pane`.
    pub fn pane(&self, pane: PaneId) -> Option<&PaneLayout> {
        self.panes.iter().find(|p| p.pane == pane)
    }

    /// Pane rectangles, for directional focus. They include the panes hidden
    /// behind one that has the whole screen.
    pub fn pane_rects(&self) -> Vec<(PaneId, Rect)> {
        self.rects.clone()
    }
}

/// Clamped dock size for `total` cells, leaving `min_rest` for the editor.
pub fn clamp_dock(size: u16, total: u16, min_rest: u16) -> u16 {
    size.clamp(3, total.saturating_sub(min_rest).max(3))
}

/// Runs the layout pass.
pub fn compute(
    ws: &Workspace,
    area: Rect,
    cfg: LayoutConfig,
    info: impl Fn(&Tab) -> TabInfo,
) -> FrameLayout {
    let mut f = FrameLayout {
        area,
        ..Default::default()
    };
    let (main, status) = area.take_bottom(1.min(area.h));
    f.status = status;
    f.hits.push(status, 0, HitTarget::StatusBar);

    let mut rest = main;
    if ws.left.open && rest.w > cfg.min_pane_width + 4 {
        let size = clamp_dock(ws.left.size, rest.w, cfg.min_pane_width);
        let (dock, r) = rest.take_left(size);
        rest = r;
        let (content, handle) = (
            Rect::new(dock.x, dock.y, dock.w - 1, dock.h),
            Rect::new(dock.right() - 1, dock.y, 1, dock.h),
        );
        f.hits.push(content, 0, HitTarget::DockBody(DockSide::Left));
        f.hits
            .push(handle, 3, HitTarget::DockHandle(DockSide::Left));
        f.left_dock = Some(content);
        f.left_handle = Some(handle);
    }
    if ws.bottom.open && rest.h > cfg.min_pane_height + 3 {
        let size = clamp_dock(ws.bottom.size, rest.h, cfg.min_pane_height);
        let (r, dock) = rest.take_bottom(size);
        rest = r;
        let (handle, content) = dock.take_top(1);
        f.hits
            .push(content, 0, HitTarget::DockBody(DockSide::Bottom));
        f.hits
            .push(handle, 3, HitTarget::DockHandle(DockSide::Bottom));
        f.bottom_dock = Some(content);
        f.bottom_handle = Some(handle);
    }
    f.editor = rest;

    let mut tree = ws
        .tree
        .layout(rest, cfg.min_pane_width, cfg.min_pane_height);
    f.rects.clone_from(&tree.panes);
    if let Some(pane) = ws.zoomed() {
        tree.panes = vec![(pane, rest)];
        tree.dividers.clear();
    }
    for d in &tree.dividers {
        f.hits.push(d.rect, 3, HitTarget::Divider { node: d.node });
    }
    f.dividers = tree.dividers;
    for (pane_id, rect) in tree.panes {
        let Some(pane) = ws.pane(pane_id) else {
            continue;
        };
        let (tab_bar, body) = rect.take_top(1);
        f.hits.push(tab_bar, 0, HitTarget::TabBar { pane: pane_id });
        f.hits
            .push(body, 0, HitTarget::EditorBody { pane: pane_id });
        let labels: Vec<(TabId, String)> = pane
            .tabs
            .iter()
            .map(|t| {
                let i = info(t);
                (
                    t.id,
                    format!(" {} {} ", i.title, if i.dirty { '●' } else { '×' }),
                )
            })
            .collect();
        let tabs = place_tabs(tab_bar, &labels, pane.active);
        for s in &tabs {
            f.hits.push(
                s.rect,
                1,
                HitTarget::Tab {
                    pane: pane_id,
                    tab: s.tab,
                },
            );
            f.hits.push(
                s.close,
                2,
                HitTarget::TabClose {
                    pane: pane_id,
                    tab: s.tab,
                },
            );
        }
        f.panes.push(PaneLayout {
            pane: pane_id,
            rect,
            tab_bar,
            body,
            tabs,
            focused: pane_id == ws.focused(),
        });
    }
    f
}

/// Places labels in a strip, scrolling so the active one is visible.
fn place_tabs(bar: Rect, labels: &[(TabId, String)], active: usize) -> Vec<TabSlot> {
    if labels.is_empty() {
        return Vec::new();
    }
    let active = active.min(labels.len() - 1);
    let widths: Vec<u16> = labels.iter().map(|(_, l)| l.width() as u16).collect();
    let mut start = 0;
    while start < active && widths[start..=active].iter().sum::<u16>() > bar.w {
        start += 1;
    }
    let mut x = bar.x;
    let mut out = Vec::new();
    for (i, (id, label)) in labels.iter().enumerate().skip(start) {
        let w = widths[i];
        if x + w > bar.right() {
            break;
        }
        let rect = Rect::new(x, bar.y, w, 1);
        out.push(TabSlot {
            tab: *id,
            rect,
            close: Rect::new(x + w - 2, bar.y, 1, 1),
            label: label.clone(),
            active: i == active,
        });
        x += w;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Axis;
    use crate::workspace::TabContent;
    use clycody_core::DocId;

    fn info(t: &Tab) -> TabInfo {
        let DocId(n) = t.content.doc().unwrap();
        TabInfo {
            title: format!("f{n}.rs"),
            dirty: n == 2,
        }
    }

    #[test]
    fn screen_regions() {
        let mut ws = Workspace::new();
        ws.bottom.open = true;
        let f = compute(&ws, Rect::new(0, 0, 100, 30), LayoutConfig::default(), info);
        assert_eq!(f.status, Rect::new(0, 29, 100, 1));
        assert_eq!(f.left_dock, Some(Rect::new(0, 0, 27, 29)));
        assert_eq!(f.left_handle, Some(Rect::new(27, 0, 1, 29)));
        assert_eq!(f.bottom_handle, Some(Rect::new(28, 19, 72, 1)));
        assert_eq!(f.bottom_dock, Some(Rect::new(28, 20, 72, 9)));
        assert_eq!(f.editor, Rect::new(28, 0, 72, 19));
        assert_eq!(f.panes.len(), 1);
        assert!(f.panes[0].focused);
        assert_eq!(
            f.hits.hit(27, 5).unwrap().target,
            HitTarget::DockHandle(DockSide::Left)
        );
        assert_eq!(f.hits.hit(50, 29).unwrap().target, HitTarget::StatusBar);
    }

    #[test]
    fn docks_hidden_when_too_small() {
        let ws = Workspace::new();
        let f = compute(&ws, Rect::new(0, 0, 20, 5), LayoutConfig::default(), info);
        assert!(f.left_dock.is_none());
        assert_eq!(f.editor, Rect::new(0, 0, 20, 4));
        assert_eq!(clamp_dock(200, 100, 20), 80);
        assert_eq!(clamp_dock(0, 100, 20), 3);
        assert_eq!(clamp_dock(10, 5, 20), 3);
    }

    #[test]
    fn tabs_and_hits() {
        let mut ws = Workspace::new();
        ws.left.open = false;
        let p = ws.focused();
        let t1 = ws.open(p, TabContent::Document(DocId(1))).unwrap();
        let t2 = ws.open(p, TabContent::Document(DocId(2))).unwrap();
        let p2 = ws.split_focused(Axis::Vertical);
        let f = compute(&ws, Rect::new(0, 0, 81, 20), LayoutConfig::default(), info);
        let pl = f.pane(p).unwrap();
        assert_eq!(pl.tabs[0].label, " f1.rs × ");
        assert_eq!(pl.tabs[1].label, " f2.rs ● ");
        assert!(pl.tabs[1].active && !pl.tabs[0].active);
        assert_eq!(pl.tabs[1].rect.x, 9);
        assert_eq!(
            f.hits.hit(1, 0).unwrap().target,
            HitTarget::Tab { pane: p, tab: t1 }
        );
        assert_eq!(
            f.hits.hit(16, 0).unwrap().target,
            HitTarget::TabClose { pane: p, tab: t2 }
        );
        assert_eq!(
            f.hits.hit(30, 0).unwrap().target,
            HitTarget::TabBar { pane: p }
        );
        assert_eq!(
            f.hits.hit(5, 5).unwrap().target,
            HitTarget::EditorBody { pane: p }
        );
        assert_eq!(
            f.hits.hit(40, 5).unwrap().target,
            HitTarget::Divider { node: 0 }
        );
        assert!(f.pane(p2).unwrap().focused);
        assert_eq!(f.pane_rects().len(), 2);
    }

    #[test]
    fn tab_strip_scrolls_to_active() {
        let ids: Vec<(TabId, String)> = (0..5)
            .map(|i| (TabId(i), "0123456789".to_string()))
            .collect();
        let slots = place_tabs(Rect::new(0, 0, 25, 1), &ids, 4);
        assert_eq!(
            slots.iter().map(|s| s.tab.0).collect::<Vec<_>>(),
            vec![3, 4]
        );
        assert!(slots[1].active);
        let slots = place_tabs(Rect::new(0, 0, 25, 1), &ids, 0);
        assert_eq!(slots.len(), 2);
        assert!(place_tabs(Rect::new(0, 0, 25, 1), &[], 0).is_empty());
    }
}
