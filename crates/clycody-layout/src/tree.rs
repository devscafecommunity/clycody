//! Arena-backed binary split tree.

use crate::geom::Rect;
use crate::workspace::PaneId;

/// Index of a node in the split arena.
pub type SplitNodeId = u32;

/// Split orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Children stacked top / bottom.
    Horizontal,
    /// Children side by side, left / right.
    Vertical,
}

/// Focus movement direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Towards smaller x.
    Left,
    /// Towards larger x.
    Right,
    /// Towards smaller y.
    Up,
    /// Towards larger y.
    Down,
}

/// Node of the split tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitNode {
    /// A pane.
    Leaf(PaneId),
    /// Two children separated by a 1-cell divider.
    Split {
        /// Orientation.
        axis: Axis,
        /// Share of the first child, clamped to `0.1..=0.9`.
        ratio: f32,
        /// Left / top child.
        first: SplitNodeId,
        /// Right / bottom child.
        second: SplitNodeId,
    },
}

/// A divider produced by the layout pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Divider {
    /// Owning split node.
    pub node: SplitNodeId,
    /// Orientation of the split.
    pub axis: Axis,
    /// The 1-cell line itself.
    pub rect: Rect,
    /// Whole area of the split (used to turn a drag position into a ratio).
    pub span: Rect,
}

/// Result of laying out the tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeLayout {
    /// Pane rectangles, in tree order.
    pub panes: Vec<(PaneId, Rect)>,
    /// Dividers.
    pub dividers: Vec<Divider>,
}

/// Binary tree of splits stored in a flat arena.
#[derive(Debug, Clone)]
pub struct SplitTree {
    nodes: Vec<Option<SplitNode>>,
    parents: Vec<Option<SplitNodeId>>,
    root: SplitNodeId,
}

/// Minimum ratio of a split.
pub const MIN_RATIO: f32 = 0.1;
/// Maximum ratio of a split.
pub const MAX_RATIO: f32 = 0.9;

impl SplitTree {
    /// Tree with a single pane.
    pub fn new(pane: PaneId) -> Self {
        Self {
            nodes: vec![Some(SplitNode::Leaf(pane))],
            parents: vec![None],
            root: 0,
        }
    }

    /// Root node id.
    pub fn root(&self) -> SplitNodeId {
        self.root
    }

    /// Node by id.
    pub fn node(&self, id: SplitNodeId) -> Option<SplitNode> {
        self.nodes.get(id as usize).copied().flatten()
    }

    fn alloc(&mut self, node: SplitNode, parent: Option<SplitNodeId>) -> SplitNodeId {
        if let Some(i) = self.nodes.iter().position(Option::is_none) {
            self.nodes[i] = Some(node);
            self.parents[i] = parent;
            i as SplitNodeId
        } else {
            self.nodes.push(Some(node));
            self.parents.push(parent);
            (self.nodes.len() - 1) as SplitNodeId
        }
    }

    /// Leaf node holding `pane`.
    pub fn leaf_of(&self, pane: PaneId) -> Option<SplitNodeId> {
        self.nodes
            .iter()
            .position(|n| matches!(n, Some(SplitNode::Leaf(p)) if *p == pane))
            .map(|i| i as SplitNodeId)
    }

    /// Panes in tree order (left-to-right / top-to-bottom).
    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect(self.root, &mut out);
        out
    }

    fn collect(&self, id: SplitNodeId, out: &mut Vec<PaneId>) {
        match self.node(id) {
            Some(SplitNode::Leaf(p)) => out.push(p),
            Some(SplitNode::Split { first, second, .. }) => {
                self.collect(first, out);
                self.collect(second, out);
            }
            None => {}
        }
    }

    /// Splits `pane`, placing `new_pane` after it. Returns false if `pane` is unknown.
    pub fn split(&mut self, pane: PaneId, axis: Axis, new_pane: PaneId) -> bool {
        self.split_at(pane, axis, new_pane, false)
    }

    /// Splits `pane`, placing `new_pane` before it (left / above) when
    /// `before`, else after it.
    pub fn split_at(&mut self, pane: PaneId, axis: Axis, new_pane: PaneId, before: bool) -> bool {
        let Some(at) = self.leaf_of(pane) else {
            return false;
        };
        let (a, b) = if before {
            (new_pane, pane)
        } else {
            (pane, new_pane)
        };
        let first = self.alloc(SplitNode::Leaf(a), Some(at));
        let second = self.alloc(SplitNode::Leaf(b), Some(at));
        self.nodes[at as usize] = Some(SplitNode::Split {
            axis,
            ratio: 0.5,
            first,
            second,
        });
        true
    }

    /// Removes `pane`; its sibling takes the parent's place. The last pane
    /// cannot be removed.
    pub fn remove(&mut self, pane: PaneId) -> bool {
        let Some(leaf) = self.leaf_of(pane) else {
            return false;
        };
        let Some(parent) = self.parents[leaf as usize] else {
            return false;
        };
        let Some(SplitNode::Split { first, second, .. }) = self.node(parent) else {
            return false;
        };
        let sibling = if first == leaf { second } else { first };
        let sibling_node = self.nodes[sibling as usize].take();
        self.nodes[leaf as usize] = None;
        self.parents[leaf as usize] = None;
        self.parents[sibling as usize] = None;
        if let Some(SplitNode::Split { first, second, .. }) = sibling_node {
            self.parents[first as usize] = Some(parent);
            self.parents[second as usize] = Some(parent);
        }
        self.nodes[parent as usize] = sibling_node;
        true
    }

    /// The divider on the `dir` side of `pane`: the nearest enclosing split
    /// along that axis with `pane` on the other side of it.
    pub fn divider_beside(&self, pane: PaneId, dir: Direction) -> Option<SplitNodeId> {
        let (want_axis, pane_first) = match dir {
            Direction::Left => (Axis::Vertical, false),
            Direction::Right => (Axis::Vertical, true),
            Direction::Up => (Axis::Horizontal, false),
            Direction::Down => (Axis::Horizontal, true),
        };
        let mut child = self.leaf_of(pane)?;
        while let Some(parent) = self.parents[child as usize] {
            if let Some(SplitNode::Split { axis, first, .. }) = self.node(parent) {
                if axis == want_axis && (first == child) == pane_first {
                    return Some(parent);
                }
            }
            child = parent;
        }
        None
    }

    /// Ratio of split `node`.
    pub fn ratio(&self, node: SplitNodeId) -> Option<f32> {
        match self.node(node)? {
            SplitNode::Split { ratio, .. } => Some(ratio),
            SplitNode::Leaf(_) => None,
        }
    }

    /// Sets every split back to 50/50.
    pub fn equalize(&mut self) {
        for n in self.nodes.iter_mut().flatten() {
            if let SplitNode::Split { ratio, .. } = n {
                *ratio = 0.5;
            }
        }
    }

    /// Sets the ratio of split `node` (clamped). Returns false if not a split.
    pub fn set_ratio(&mut self, node: SplitNodeId, value: f32) -> bool {
        match self.nodes.get_mut(node as usize) {
            Some(Some(SplitNode::Split { ratio, .. })) => {
                *ratio = clamp_ratio(value);
                true
            }
            _ => false,
        }
    }

    /// Computes pane rectangles inside `area`, honouring minimum sizes when possible.
    pub fn layout(&self, area: Rect, min_w: u16, min_h: u16) -> TreeLayout {
        let mut out = TreeLayout::default();
        self.layout_node(self.root, area, min_w, min_h, &mut out);
        out
    }

    fn layout_node(
        &self,
        id: SplitNodeId,
        area: Rect,
        min_w: u16,
        min_h: u16,
        out: &mut TreeLayout,
    ) {
        match self.node(id) {
            Some(SplitNode::Leaf(p)) => out.panes.push((p, area)),
            Some(SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            }) => {
                let total = match axis {
                    Axis::Vertical => area.w,
                    Axis::Horizontal => area.h,
                };
                let min = match axis {
                    Axis::Vertical => min_w,
                    Axis::Horizontal => min_h,
                };
                let a = split_len(total, ratio, min);
                let (ra, div, rb) = match axis {
                    Axis::Vertical => {
                        let avail = area.w.saturating_sub(1);
                        (
                            Rect::new(area.x, area.y, a, area.h),
                            Rect::new(area.x + a, area.y, area.w.min(1), area.h),
                            Rect::new(area.x + a + 1, area.y, avail.saturating_sub(a), area.h),
                        )
                    }
                    Axis::Horizontal => {
                        let avail = area.h.saturating_sub(1);
                        (
                            Rect::new(area.x, area.y, area.w, a),
                            Rect::new(area.x, area.y + a, area.w, area.h.min(1)),
                            Rect::new(area.x, area.y + a + 1, area.w, avail.saturating_sub(a)),
                        )
                    }
                };
                self.layout_node(first, ra, min_w, min_h, out);
                out.dividers.push(Divider {
                    node: id,
                    axis,
                    rect: div,
                    span: area,
                });
                self.layout_node(second, rb, min_w, min_h, out);
            }
            None => {}
        }
    }
}

/// Ratio for divider `d` when dragged to `(col, row)`.
pub fn ratio_at(d: &Divider, col: u16, row: u16) -> f32 {
    let (pos, start, len) = match d.axis {
        Axis::Vertical => (col, d.span.x, d.span.w),
        Axis::Horizontal => (row, d.span.y, d.span.h),
    };
    let avail = len.saturating_sub(1).max(1) as f32;
    clamp_ratio(pos.saturating_sub(start) as f32 / avail)
}

fn clamp_ratio(r: f32) -> f32 {
    if r.is_nan() {
        0.5
    } else {
        r.clamp(MIN_RATIO, MAX_RATIO)
    }
}

/// Length of the first child for `total` cells (one goes to the divider).
fn split_len(total: u16, ratio: f32, min: u16) -> u16 {
    let avail = total.saturating_sub(1);
    let want = (avail as f32 * ratio).round() as u16;
    if avail >= min.saturating_mul(2) {
        want.clamp(min, avail - min)
    } else {
        avail / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dividers_beside_a_pane_and_splitting_before() {
        let (a, b, c) = (PaneId(1), PaneId(2), PaneId(3));
        let mut t = SplitTree::new(a);
        // a | (b / c), with c added above b.
        t.split(a, Axis::Vertical, b);
        t.split_at(b, Axis::Horizontal, c, true);
        assert_eq!(t.panes(), vec![a, c, b]);
        let root = t.root();
        assert_eq!(t.divider_beside(a, Direction::Right), Some(root));
        assert_eq!(t.divider_beside(a, Direction::Left), None);
        assert_eq!(
            t.divider_beside(b, Direction::Left),
            Some(root),
            "through the inner split"
        );
        let inner = t.divider_beside(b, Direction::Up).unwrap();
        assert_eq!(t.divider_beside(c, Direction::Down), Some(inner));
        assert_eq!(t.divider_beside(c, Direction::Up), None);
        t.set_ratio(root, 0.8);
        assert_eq!(t.ratio(root), Some(0.8));
        t.equalize();
        assert_eq!(t.ratio(root), Some(0.5));
        assert_eq!(t.ratio(t.leaf_of(a).unwrap()), None);
    }

    fn p(n: u64) -> PaneId {
        PaneId(n)
    }

    #[test]
    fn split_layout_and_order() {
        let mut t = SplitTree::new(p(1));
        assert!(t.split(p(1), Axis::Vertical, p(2)));
        assert!(t.split(p(2), Axis::Horizontal, p(3)));
        assert!(!t.split(p(9), Axis::Vertical, p(4)));
        assert_eq!(t.panes(), vec![p(1), p(2), p(3)]);
        let l = t.layout(Rect::new(0, 0, 81, 21), 10, 3);
        assert_eq!(l.panes[0], (p(1), Rect::new(0, 0, 40, 21)));
        assert_eq!(l.panes[1], (p(2), Rect::new(41, 0, 40, 10)));
        assert_eq!(l.panes[2], (p(3), Rect::new(41, 11, 40, 10)));
        assert_eq!(l.dividers.len(), 2);
        assert_eq!(l.dividers[0].rect, Rect::new(40, 0, 1, 21));
        assert_eq!(l.dividers[1].rect, Rect::new(41, 10, 40, 1));
    }

    #[test]
    fn ratio_clamps_and_min_sizes() {
        let mut t = SplitTree::new(p(1));
        t.split(p(1), Axis::Vertical, p(2));
        let root = t.root();
        assert!(t.set_ratio(root, 0.0));
        assert!(matches!(t.node(root), Some(SplitNode::Split { ratio, .. }) if ratio == MIN_RATIO));
        let l = t.layout(Rect::new(0, 0, 101, 10), 20, 3);
        assert_eq!(l.panes[0].1.w, 20, "min width wins over ratio");
        assert!(!t.set_ratio(1, 0.3), "leaf has no ratio");
        let tiny = t.layout(Rect::new(0, 0, 11, 10), 20, 3);
        assert_eq!(tiny.panes[0].1.w, 5);
        assert_eq!(tiny.panes[1].1.w, 5);
    }

    #[test]
    fn ratio_from_drag() {
        let d = Divider {
            node: 0,
            axis: Axis::Vertical,
            rect: Rect::new(50, 0, 1, 10),
            span: Rect::new(0, 0, 101, 10),
        };
        assert!((ratio_at(&d, 25, 0) - 0.25).abs() < 1e-6);
        assert_eq!(ratio_at(&d, 0, 0), MIN_RATIO);
        assert_eq!(ratio_at(&d, 100, 0), MAX_RATIO);
        let h = Divider {
            axis: Axis::Horizontal,
            span: Rect::new(0, 10, 10, 21),
            ..d
        };
        assert!((ratio_at(&h, 0, 20) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn remove_promotes_sibling_subtree() {
        let mut t = SplitTree::new(p(1));
        t.split(p(1), Axis::Vertical, p(2));
        t.split(p(2), Axis::Horizontal, p(3));
        assert!(t.remove(p(1)));
        assert_eq!(t.panes(), vec![p(2), p(3)]);
        assert!(matches!(
            t.node(t.root()),
            Some(SplitNode::Split {
                axis: Axis::Horizontal,
                ..
            })
        ));
        assert!(t.remove(p(3)));
        assert_eq!(t.panes(), vec![p(2)]);
        assert!(!t.remove(p(2)), "last pane stays");
        assert!(!t.remove(p(7)));
        // Freed slots are reused and parents stay consistent.
        assert!(t.split(p(2), Axis::Vertical, p(4)));
        assert!(t.remove(p(2)));
        assert_eq!(t.panes(), vec![p(4)]);
        assert_eq!(
            t.layout(Rect::new(0, 0, 10, 10), 1, 1).panes,
            vec![(p(4), Rect::new(0, 0, 10, 10))]
        );
    }
}
