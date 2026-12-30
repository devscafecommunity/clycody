//! Terminal-cell geometry.

/// Rectangle in terminal cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    /// Left column.
    pub x: u16,
    /// Top row.
    pub y: u16,
    /// Width in columns.
    pub w: u16,
    /// Height in rows.
    pub h: u16,
}

impl Rect {
    /// New rectangle.
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    /// One past the right edge.
    pub fn right(self) -> u16 {
        self.x.saturating_add(self.w)
    }

    /// One past the bottom edge.
    pub fn bottom(self) -> u16 {
        self.y.saturating_add(self.h)
    }

    /// True when the rectangle has no area.
    pub fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// Whether the cell `(col, row)` lies inside.
    pub fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.right() && row >= self.y && row < self.bottom()
    }

    /// Splits off `n` rows from the top: `(top, rest)`.
    pub fn take_top(self, n: u16) -> (Rect, Rect) {
        let n = n.min(self.h);
        (
            Rect::new(self.x, self.y, self.w, n),
            Rect::new(self.x, self.y + n, self.w, self.h - n),
        )
    }

    /// Splits off `n` rows from the bottom: `(rest, bottom)`.
    pub fn take_bottom(self, n: u16) -> (Rect, Rect) {
        let n = n.min(self.h);
        (
            Rect::new(self.x, self.y, self.w, self.h - n),
            Rect::new(self.x, self.bottom() - n, self.w, n),
        )
    }

    /// Splits off `n` columns from the left: `(left, rest)`.
    pub fn take_left(self, n: u16) -> (Rect, Rect) {
        let n = n.min(self.w);
        (
            Rect::new(self.x, self.y, n, self.h),
            Rect::new(self.x + n, self.y, self.w - n, self.h),
        )
    }

    /// Rectangle of `w`×`h` centred in `self` (clamped).
    pub fn centered(self, w: u16, h: u16) -> Rect {
        let w = w.min(self.w);
        let h = h.min(self.h);
        Rect::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_and_edges() {
        let r = Rect::new(2, 3, 4, 2);
        assert!(r.contains(2, 3) && r.contains(5, 4));
        assert!(!r.contains(6, 3) && !r.contains(2, 5) && !r.contains(1, 3));
        assert_eq!((r.right(), r.bottom()), (6, 5));
        assert!(Rect::new(0, 0, 0, 3).is_empty());
    }

    #[test]
    fn slicing() {
        let r = Rect::new(0, 0, 10, 5);
        assert_eq!(
            r.take_top(1),
            (Rect::new(0, 0, 10, 1), Rect::new(0, 1, 10, 4))
        );
        assert_eq!(
            r.take_bottom(2),
            (Rect::new(0, 0, 10, 3), Rect::new(0, 3, 10, 2))
        );
        assert_eq!(r.take_left(20).0, r);
        assert_eq!(r.centered(4, 3), Rect::new(3, 1, 4, 3));
        assert_eq!(r.centered(40, 30), r);
    }
}
