//! Which bracket closes which.

/// A bracket in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bracket {
    /// Char index.
    pub pos: usize,
    /// It is the opening one.
    pub opens: bool,
    /// How many pairs are around it.
    pub depth: usize,
    /// The other one of the pair; `None` if it was never closed or opened.
    pub partner: Option<usize>,
}

/// Brackets of a document, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brackets(Vec<Bracket>);

/// The bracket that closes `open`.
pub fn closer(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    })
}

impl Brackets {
    /// Pairs `found`, the `(position, bracket)`s of a document in order.
    pub fn pair(found: impl IntoIterator<Item = (usize, char)>) -> Self {
        let mut all: Vec<Bracket> = Vec::new();
        // Open ones: index in `all`, and what closes them.
        let mut open: Vec<(usize, char)> = Vec::new();
        for (pos, c) in found {
            let mut new = Bracket {
                pos,
                opens: closer(c).is_some(),
                depth: open.len(),
                partner: None,
            };
            if let Some(close) = closer(c) {
                open.push((all.len(), close));
            } else if let Some(at) = open.iter().rposition(|(_, close)| *close == c) {
                // Whatever opened after its partner was never closed.
                let (first, _) = open[at];
                open.truncate(at);
                all[first].partner = Some(pos);
                new.partner = Some(all[first].pos);
                new.depth = all[first].depth;
            }
            all.push(new);
        }
        Self(all)
    }

    /// Follows an edit that replaced `old` with `new` chars, until they are
    /// paired again: those after it move, those in it are gone.
    pub fn shift(&mut self, old: std::ops::Range<usize>, new: usize) {
        let moved = |pos: usize| match pos {
            p if p < old.start => Some(p),
            p if p >= old.end => Some(p - old.len() + new),
            _ => None,
        };
        self.0.retain_mut(|b| {
            let Some(pos) = moved(b.pos) else {
                return false;
            };
            b.pos = pos;
            // One that lost its partner is not marked before it is certain.
            b.partner = b.partner.map(|p| moved(p).unwrap_or(pos));
            true
        });
    }

    /// Brackets in `chars`.
    pub fn within(&self, chars: std::ops::Range<usize>) -> &[Bracket] {
        let first = self.0.partition_point(|b| b.pos < chars.start);
        let last = self.0.partition_point(|b| b.pos < chars.end);
        &self.0[first..last.max(first)]
    }

    /// The bracket at char `pos`.
    pub fn at(&self, pos: usize) -> Option<Bracket> {
        let i = self.0.binary_search_by_key(&pos, |b| b.pos).ok()?;
        Some(self.0[i])
    }

    /// The bracket a cursor at `pos` is on, else the one just before it.
    pub fn beside(&self, pos: usize) -> Option<Bracket> {
        self.at(pos).or_else(|| self.at(pos.checked_sub(1)?))
    }

    /// The last one opened before `pos` and not closed before it.
    pub fn open_at(&self, pos: usize) -> Option<Bracket> {
        let before = &self.0[..self.0.partition_point(|b| b.pos < pos)];
        let open = |b: &&Bracket| b.opens && b.partner.is_none_or(|p| p >= pos);
        before.iter().rev().find(open).copied()
    }

    /// The one that opens the innermost pair around `pos`.
    pub fn around(&self, pos: usize) -> Option<Bracket> {
        let before = &self.0[..self.0.partition_point(|b| b.pos < pos)];
        let opens = |b: &&Bracket| b.partner.is_some_and(|p| p >= pos);
        before.iter().rev().find(opens).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(text: &str) -> Brackets {
        let found = text.chars().enumerate();
        Brackets::pair(found.filter(|(_, c)| "()[]{}".contains(*c)))
    }

    #[test]
    fn nested_pairs() {
        let b = pair("f(a[1], {})");
        assert_eq!(b.at(1).unwrap().partner, Some(10));
        assert_eq!(b.at(10).unwrap().partner, Some(1));
        let depths: Vec<_> = b.within(0..99).iter().map(|b| b.depth).collect();
        assert_eq!(depths, [0, 1, 1, 1, 1, 0]);
        assert_eq!(b.within(3..6).len(), 2);
        assert!(b.at(0).is_none());
    }

    #[test]
    fn unclosed_ones_do_not_break_the_rest() {
        // The `[` is never closed; the braces still match.
        let b = pair("{ [ ( ) }");
        assert_eq!(b.at(0).unwrap().partner, Some(8));
        assert_eq!(b.at(2).unwrap().partner, None);
        assert_eq!(b.at(4).unwrap().partner, Some(6));
        let b = pair(") (");
        assert!(b.within(0..3).iter().all(|b| b.partner.is_none()));
    }

    #[test]
    fn follow_an_edit() {
        let mut b = pair("(a) [b]");
        b.shift(1..2, 3);
        let all: Vec<_> = b.within(0..99).iter().map(|b| (b.pos, b.partner)).collect();
        assert_eq!(
            all,
            [(0, Some(4)), (4, Some(0)), (6, Some(8)), (8, Some(6))]
        );
        b.shift(8..9, 0);
        assert_eq!(b.within(0..99).len(), 3);
        assert_eq!(b.at(6).unwrap().partner, Some(6));
    }

    #[test]
    fn beside_and_around_a_cursor() {
        let b = pair("(a (b) c)");
        assert_eq!(b.beside(3).unwrap().pos, 3);
        assert_eq!(b.beside(9).unwrap().pos, 8, "just after it");
        assert!(b.beside(2).is_none());
        assert_eq!(b.around(4).unwrap().pos, 3);
        assert_eq!(b.around(7).unwrap().pos, 0);
        assert!(b.around(0).is_none() && b.around(9).is_none());
        let b = pair("( [ ] { ");
        assert_eq!(b.open_at(6).unwrap().pos, 0);
        assert_eq!(b.open_at(8).unwrap().pos, 6, "closed or not");
    }
}
