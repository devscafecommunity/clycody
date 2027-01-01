//! Mouse hit-testing: ordered targets built during the layout pass.

use crate::geom::Rect;
use crate::tree::SplitNodeId;
use crate::workspace::{DockSide, PaneId, TabId};

/// Something the mouse can land on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    /// A tab label.
    Tab {
        /// Owning pane.
        pane: PaneId,
        /// Tab.
        tab: TabId,
    },
    /// The close button of a tab.
    TabClose {
        /// Owning pane.
        pane: PaneId,
        /// Tab.
        tab: TabId,
    },
    /// Empty part of a pane's tab strip.
    TabBar {
        /// Pane.
        pane: PaneId,
    },
    /// Arrow that scrolls a pane's tab strip.
    TabScroll {
        /// Pane.
        pane: PaneId,
        /// To the right, not the left.
        right: bool,
    },
    /// Divider between two splits.
    Divider {
        /// Split node owning the divider.
        node: SplitNodeId,
    },
    /// Resize handle of a dock.
    DockHandle(DockSide),
    /// Content area of a dock.
    DockBody(DockSide),
    /// The nth tab in a dock's header.
    DockTab(DockSide, usize),
    /// The nth scrollbar or minimap of the frame.
    Slider(usize),
    /// Text area of an editor pane.
    EditorBody {
        /// Pane.
        pane: PaneId,
    },
    /// Status bar.
    StatusBar,
    /// A row of an overlay list (palette entries).
    OverlayRow(usize),
    /// The nth quick action of the command center.
    QuickAction(usize),
    /// Anywhere else on an overlay.
    Overlay,
    /// Outside an open overlay (click dismisses it).
    Backdrop,
}

/// A target with its rectangle and stacking order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitEntry {
    /// Area.
    pub rect: Rect,
    /// Higher wins.
    pub z: u16,
    /// What was hit.
    pub target: HitTarget,
}

/// Flat list of hit targets for one frame.
#[derive(Debug, Clone, Default)]
pub struct HitMap {
    entries: Vec<HitEntry>,
}

impl HitMap {
    /// Removes all entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Adds a target. Among equal `z`, later entries win.
    pub fn push(&mut self, rect: Rect, z: u16, target: HitTarget) {
        if !rect.is_empty() {
            self.entries.push(HitEntry { rect, z, target });
        }
    }

    /// Topmost entry under `(col, row)`.
    pub fn hit(&self, col: u16, row: u16) -> Option<HitEntry> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.rect.contains(col, row))
            .max_by_key(|(i, e)| (e.z, *i))
            .map(|(_, e)| *e)
    }

    /// All entries in insertion order.
    pub fn entries(&self) -> &[HitEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topmost_wins() {
        let mut m = HitMap::default();
        m.push(Rect::new(0, 0, 10, 10), 0, HitTarget::StatusBar);
        m.push(Rect::new(2, 2, 2, 2), 5, HitTarget::Overlay);
        m.push(Rect::new(0, 0, 10, 10), 0, HitTarget::Backdrop);
        m.push(Rect::new(0, 0, 0, 0), 9, HitTarget::Overlay);
        assert_eq!(m.entries().len(), 3, "empty rects are skipped");
        assert_eq!(m.hit(3, 3).unwrap().target, HitTarget::Overlay);
        assert_eq!(
            m.hit(0, 0).unwrap().target,
            HitTarget::Backdrop,
            "later wins on tie"
        );
        assert!(m.hit(20, 0).is_none());
        m.clear();
        assert!(m.hit(3, 3).is_none());
    }
}
