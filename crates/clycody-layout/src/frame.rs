//! The layout pass: workspace + terminal size → rectangles + hit map.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::geom::Rect;
use crate::hit::{HitMap, HitTarget};
use crate::tree::Divider;
use crate::workspace::{DockSide, PaneId, Strip, Tab, TabId, Workspace};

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

/// An arrow that scrolls a tab strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrow {
    /// Cells that react to the mouse.
    pub rect: Rect,
    /// To the right, not the left.
    pub right: bool,
    /// There are tabs that way.
    pub more: bool,
}

/// Cells of each arrow.
const ARROW: u16 = 2;
/// Narrower strips have no arrows.
const ARROWS_MIN: u16 = 12;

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
    /// Arrows at the end of the strip, when the tabs do not fit.
    pub arrows: Vec<Arrow>,
    /// Scroll position of the strip, to keep for the next frame.
    pub strip: Strip,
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
        let (tabs, arrows, strip) = place_tabs(tab_bar, &labels, pane.active, pane.strip);
        for a in &arrows {
            let (pane, right) = (pane_id, a.right);
            f.hits.push(a.rect, 1, HitTarget::TabScroll { pane, right });
        }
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
            arrows,
            strip,
            focused: pane_id == ws.focused(),
        });
    }
    f
}

/// Places labels in a strip, from where it is scrolled to. The active tab is
/// brought into view when it, its place or the width is new.
fn place_tabs(
    bar: Rect,
    labels: &[(TabId, String)],
    active: usize,
    strip: Strip,
) -> (Vec<TabSlot>, Vec<Arrow>, Strip) {
    if labels.is_empty() {
        return Default::default();
    }
    let active = active.min(labels.len() - 1);
    let widths: Vec<usize> = labels.iter().map(|(_, l)| l.width()).collect();
    let overflow = widths.iter().sum::<usize>() > bar.w as usize;
    let arrows = overflow && bar.w >= ARROWS_MIN;
    let room = bar.w - if arrows { 2 * ARROW } else { 0 };
    let fits = |from: usize, to: usize| widths[from..=to].iter().sum::<usize>() <= room as usize;
    let end = labels.len() - 1;
    // Farther would leave room unused.
    let last = (0..end).find(|i| fits(*i, end)).unwrap_or(end);
    let seen = Some((labels[active].0, active, bar.w));
    let mut first = strip.first.min(last);
    if strip.seen != seen {
        first = first.min(active);
        while first < active && !fits(first, active) {
            first += 1;
        }
    }
    let right = bar.x + room;
    let mut x = bar.x;
    let mut out: Vec<TabSlot> = Vec::new();
    for (i, (id, label)) in labels.iter().enumerate().skip(first) {
        let free = right - x;
        // One wider than the strip is cut, so there is always one.
        let label = match widths[i] <= free as usize {
            true => label.clone(),
            false if out.is_empty() && free > 4 => cut(label, free as usize),
            false => break,
        };
        let w = label.width() as u16;
        out.push(TabSlot {
            tab: *id,
            rect: Rect::new(x, bar.y, w, 1),
            close: Rect::new(x + w - 2, bar.y, 1, 1),
            label,
            active: i == active,
        });
        x += w;
    }
    let arrow = |right_way: bool| Arrow {
        rect: Rect::new(right + if right_way { ARROW } else { 0 }, bar.y, ARROW, 1),
        right: right_way,
        more: if right_way {
            first + out.len() < labels.len()
        } else {
            first > 0
        },
    };
    let arrows = match arrows {
        true => vec![arrow(false), arrow(true)],
        false => Vec::new(),
    };
    (out, arrows, Strip { first, seen })
}

/// A tab's label cut to `width` cells. Its last two are the close button.
fn cut(label: &str, width: usize) -> String {
    let button = label.char_indices().rev().nth(1).map_or(0, |(i, _)| i);
    let (title, button) = label.split_at(button);
    let mut out = String::new();
    let mut used = button.width() + 2;
    for c in title.chars() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        out.push(c);
    }
    format!("{out}… {button}")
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

    fn strip(w: u16, n: u64, active: usize, strip: Strip) -> (Vec<u64>, Vec<bool>, Strip) {
        let ids: Vec<(TabId, String)> = (0..n)
            .map(|i| (TabId(i), "01234567× ".to_string()))
            .collect();
        let (slots, arrows, strip) = place_tabs(Rect::new(0, 0, w, 1), &ids, active, strip);
        (
            slots.iter().map(|s| s.tab.0).collect(),
            arrows.iter().map(|a| a.more).collect(),
            strip,
        )
    }

    #[test]
    fn tab_strip_shows_the_active_tab_until_scrolled() {
        let (tabs, more, mut s) = strip(25, 5, 4, Strip::default());
        assert_eq!((tabs, more), (vec![3, 4], vec![true, false]));
        // Scrolled away from it: it stays there, and not past either end.
        s.first = 1;
        let (tabs, more, mut s) = strip(25, 5, 4, s);
        assert_eq!((tabs, more), (vec![1, 2], vec![true, true]));
        s.first = 99;
        let (tabs, _, s) = strip(25, 5, 4, s);
        assert_eq!(tabs, [3, 4]);
        // Another tab that is in view moves nothing.
        let (tabs, _, s) = strip(25, 5, 3, s);
        assert_eq!(tabs, [3, 4]);
        let (tabs, more, s) = strip(25, 5, 0, s);
        assert_eq!((tabs, more), (vec![0, 1], vec![false, true]));
        // A narrower strip looks for the active tab again.
        let (tabs, _, s) = strip(25, 5, 1, s);
        assert_eq!(tabs, [0, 1]);
        assert_eq!(strip(15, 5, 1, s).0, [1]);
        assert_eq!(strip(50, 5, 0, s).1, [] as [bool; 0], "all fit");
        assert_eq!(strip(25, 0, 0, s).0, [] as [u64; 0]);
    }

    #[test]
    fn a_tab_wider_than_the_strip_is_cut() {
        let ids = [(TabId(1), format!(" {} × ", "é".repeat(40)))];
        let (slots, ..) = place_tabs(Rect::new(3, 0, 20, 1), &ids, 0, Strip::default());
        assert_eq!(slots[0].rect, Rect::new(3, 0, 16, 1));
        assert!(slots[0].label.ends_with("é… × "));
        assert_eq!(slots[0].close.x, 17);
    }
}
