//! Indentation: how a file is indented, and the guide lines that show it.

use std::ops::Range;

use ropey::Rope;

/// Lines looked at to tell how a file is indented.
const SAMPLE: usize = 2_000;
/// Lines looked at on each side of the cursor for its block.
const REACH: usize = 5_000;

/// One step of indentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    /// A tab character.
    Tab,
    /// This many spaces.
    Spaces(usize),
}

/// Columns of leading blanks in `line`, or `None` if there is nothing else.
pub fn indent_width(line: impl IntoIterator<Item = char>, tab_width: usize) -> Option<usize> {
    let tab_width = tab_width.max(1);
    let mut w = 0;
    for c in line {
        match c {
            ' ' => w += 1,
            '\t' => w += tab_width - w % tab_width,
            c if c.is_whitespace() => {}
            _ => return Some(w),
        }
    }
    None
}

/// How the text is indented already; `None` if it does not say.
pub fn detect(rope: &Rope) -> Option<Indent> {
    let mut tabs = 0;
    // Lines that go in by this many spaces.
    let mut steps = [0usize; 9];
    let mut last = 0;
    for line in rope.lines().take(SAMPLE) {
        if line.chars().next() == Some('\t') {
            tabs += 1;
            continue;
        }
        let Some(w) = indent_width(line.chars(), 1) else {
            continue;
        };
        // One more space is alignment (` * ` in comments).
        if (last + 2..=last + 8).contains(&w) {
            steps[w - last] += 1;
        }
        last = w;
    }
    // The smaller one on a tie: the larger is two steps at once.
    let best = (2..steps.len()).rev().max_by_key(|n| steps[*n])?;
    let spaces = steps[best];
    match (tabs, spaces) {
        (0, 0) => None,
        _ if tabs > spaces => Some(Indent::Tab),
        _ => Some(Indent::Spaces(best)),
    }
}

/// Guide lines of a document.
#[derive(Debug, Clone, Copy)]
pub struct Guides<'a> {
    /// Text.
    pub rope: &'a Rope,
    /// Columns per step.
    pub step: usize,
    /// Columns of a tab character.
    pub tab_width: usize,
}

impl Guides<'_> {
    fn width(&self, line: usize) -> Option<usize> {
        indent_width(self.rope.get_line(line)?.chars(), self.tab_width)
    }

    /// Indentation of the first line with text from `line` on, going `by`.
    fn near(&self, line: usize, by: isize) -> usize {
        let lines = std::iter::successors(Some(line), |l| l.checked_add_signed(by));
        let inside = lines.take(REACH).take_while(|l| *l < self.rope.len_lines());
        inside.filter_map(|l| self.width(l)).next().unwrap_or(0)
    }

    /// Columns with guides on `line` end before this one.
    pub fn extent(&self, line: usize) -> usize {
        self.width(line).unwrap_or_else(|| {
            // Blank: as deep as the block it is in.
            let (above, below) = (self.near(line, -1), self.near(line, 1));
            match above == below {
                true => above,
                false => above.min(below) + 1,
            }
        })
    }

    /// The guide of the block the cursor is in: its column and lines, of
    /// which only those in `shown` matter.
    pub fn active(&self, line: usize, shown: Range<usize>) -> Option<(usize, Range<usize>)> {
        let step = self.step.max(1);
        let here = self.extent(line);
        let next = self.near(line + 1, 1);
        let above = line.checked_sub(1).map_or(0, |l| self.near(l, -1));
        // On the line that opens or closes a block, that block.
        let (col, from) = match here {
            _ if next > here => (here, line + 1),
            _ if above > here => (here, line - 1),
            0 => return None,
            _ => (here - 1, line),
        };
        let col = col / step * step;
        let inside = |l: &usize| self.extent(*l) > col;
        let (top, end) = (shown.start, shown.end.min(self.rope.len_lines()));
        let up = (top.min(from)..from).rev().take(REACH).take_while(inside);
        let down = (from..end.max(from)).take(REACH).take_while(inside);
        Some((col, from - up.count()..from + down.count()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_step() {
        let of = |t: &str| detect(&Rope::from_str(t));
        assert_eq!(of("a\n  b\n    c\n  d\n"), Some(Indent::Spaces(2)));
        assert_eq!(of("a\n    b\n        c\n    b\n"), Some(Indent::Spaces(4)));
        assert_eq!(of("a\n\tb\n\t\tc\n"), Some(Indent::Tab));
        assert_eq!(of("/*\n * x\n */\na\n"), None, "alignment is no step");
        assert_eq!(of(""), None);
        let mixed = "a\n  b\na\n  b\na\n    (aligned)\n";
        assert_eq!(of(mixed), Some(Indent::Spaces(2)));
    }

    const TEXT: &str = "if a {\n    b\n\n    if c {\n        d\n    }\n}\n\ne\n";

    #[test]
    fn blank_lines_keep_the_guides_of_their_block() {
        let rope = Rope::from_str(TEXT);
        let g = Guides {
            rope: &rope,
            step: 4,
            tab_width: 4,
        };
        let all: Vec<_> = (0..9).map(|l| g.extent(l)).collect();
        assert_eq!(all, [0, 4, 4, 4, 8, 4, 0, 0, 0]);
    }

    #[test]
    fn the_block_of_the_cursor() {
        let rope = Rope::from_str(TEXT);
        let g = Guides {
            rope: &rope,
            step: 4,
            tab_width: 4,
        };
        let active = |line| g.active(line, 0..9);
        assert_eq!(active(1), Some((0, 1..6)));
        assert_eq!(active(4), Some((4, 4..5)));
        // Opening and closing lines belong to their block.
        assert_eq!(active(0), Some((0, 1..6)));
        assert_eq!(active(3), Some((4, 4..5)));
        assert_eq!(active(5), Some((4, 4..5)));
        assert_eq!(active(6), Some((0, 1..6)));
        assert_eq!(active(8), None);
        assert_eq!(g.active(1, 3..5), Some((0, 1..5)), "only what is shown");
    }
}
