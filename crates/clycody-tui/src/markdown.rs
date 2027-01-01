//! Markdown rendering for the preview: CommonMark plus the GitHub extras
//! (tables, task lists, strikethrough, alerts, footnotes) laid out into
//! styled terminal lines for a given width.
//!
//! Pure layout: no terminal access. Each output line remembers the source
//! line it came from (to follow the editor's scroll) and where its links
//! are (to make them clickable).

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use ratatui::style::{Modifier, Style};
use ropey::Rope;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme;

/// A rendered line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MdLine {
    /// Styled pieces, left to right.
    pub spans: Vec<(String, Style)>,
    /// Background painted across the whole width (code blocks).
    pub fill: Option<Style>,
    /// Zero-based source line of the block this line belongs to.
    pub source_line: usize,
    /// Links on this line: `(first cell, end cell, target)`.
    pub links: Vec<(usize, usize, String)>,
}

impl MdLine {
    /// Plain text of the line.
    pub fn text(&self) -> String {
        self.spans.iter().map(|(t, _)| t.as_str()).collect()
    }
}

/// A block of code. Its heading is a line of its own, drawn by the view: the
/// language, and the button that copies the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// Rendered line of the heading.
    pub row: usize,
    /// Cells before the block: of a list or quote it is in.
    pub indent: usize,
    /// Language, as the document names it.
    pub lang: String,
    /// The code as written.
    pub code: String,
}

/// A rendered document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    /// Lines, top to bottom.
    pub lines: Vec<MdLine>,
    /// Heading anchors (`#slug`) and the line they start on.
    pub anchors: Vec<(String, usize)>,
    /// Blocks of code, top to bottom.
    pub code: Vec<CodeBlock>,
    /// Cells of the widest line. Text wraps, but code and tables do not.
    pub width: usize,
}

impl Rendered {
    /// First rendered line of source line `line` or later.
    pub fn row_of_source(&self, line: usize) -> usize {
        self.lines.partition_point(|l| l.source_line < line)
    }

    /// Link target under cell `col` of rendered line `row`.
    pub fn link_at(&self, row: usize, col: usize) -> Option<&str> {
        self.lines
            .get(row)?
            .links
            .iter()
            .find(|(a, b, _)| *a <= col && col < *b)
            .map(|(_, _, t)| t.as_str())
    }

    /// Line of the heading with anchor `slug`.
    pub fn anchor(&self, slug: &str) -> Option<usize> {
        let slug = slug.trim_start_matches('#').to_lowercase();
        self.anchors
            .iter()
            .find(|(s, _)| *s == slug)
            .map(|(_, r)| *r)
    }
}

/// GitHub-style anchor of a heading.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

// ----- styles ---------------------------------------------------------------

fn heading_style(level: HeadingLevel) -> Style {
    theme::token(match level {
        HeadingLevel::H1 => "markdown.heading1",
        HeadingLevel::H2 => "markdown.heading2",
        HeadingLevel::H3 => "markdown.heading3",
        _ => "markdown.heading",
    })
}

fn code_inline() -> Style {
    theme::token("markdown.code")
}

fn code_block() -> Style {
    theme::token("markdown.codeBlock")
}

fn link_style() -> Style {
    theme::token("markdown.link")
}

fn marker() -> Style {
    theme::token("markdown.marker")
}

fn alert(kind: BlockQuoteKind) -> (&'static str, Style) {
    let (label, token) = match kind {
        BlockQuoteKind::Note => ("ℹ Note", "markdown.alert.note"),
        BlockQuoteKind::Tip => ("✔ Tip", "markdown.alert.tip"),
        BlockQuoteKind::Important => ("❢ Important", "markdown.alert.important"),
        BlockQuoteKind::Warning => ("⚠ Warning", "markdown.alert.warning"),
        BlockQuoteKind::Caution => ("✖ Caution", "markdown.alert.caution"),
    };
    (label, theme::token(token))
}

// ----- layout ---------------------------------------------------------------

/// Inline text piece; `link` is set inside links.
#[derive(Debug, Clone)]
struct Seg {
    text: String,
    style: Style,
    link: Option<String>,
}

/// Open container blocks, outermost first.
#[derive(Debug, Clone)]
enum Container {
    Quote(Style),
    /// List item: its marker (printed on its first line only) and width.
    Item {
        marker: String,
        width: usize,
        used: bool,
    },
    Footnote,
}

#[derive(Debug, Default)]
struct TableState {
    aligns: Vec<Alignment>,
    rows: Vec<Vec<String>>,
    header_rows: usize,
    cell: String,
    source_line: usize,
}

struct Builder<'s> {
    width: usize,
    out: Rendered,
    line_starts: Vec<usize>,
    source: &'s str,
    containers: Vec<Container>,
    /// Ordered list counters (None = bullet list), innermost last.
    lists: Vec<Option<u64>>,
    /// Inline style modifiers.
    bold: usize,
    italic: usize,
    strike: usize,
    link: Option<String>,
    image: bool,
    heading: Option<HeadingLevel>,
    segs: Vec<Seg>,
    code: Option<(Option<String>, String)>,
    table: Option<TableState>,
    /// Source line of the block being built.
    block_line: usize,
    /// A blank line goes before the next block.
    gap: bool,
    /// Inside front matter (not shown).
    metadata: bool,
}

impl<'s> Builder<'s> {
    fn source_line(&self, offset: usize) -> usize {
        self.line_starts
            .partition_point(|s| *s <= offset)
            .saturating_sub(1)
    }

    fn inline_style(&self) -> Style {
        let mut s = match self.heading {
            Some(level) => heading_style(level),
            None => theme::text(),
        };
        if self.bold > 0 {
            s = s.add_modifier(Modifier::BOLD);
        }
        if self.italic > 0 {
            s = s.add_modifier(Modifier::ITALIC);
        }
        if self.strike > 0 {
            s = s.add_modifier(Modifier::CROSSED_OUT);
        }
        if self.link.is_some() {
            s = s.patch(link_style());
        }
        if self.image {
            s = s.patch(marker()).add_modifier(Modifier::ITALIC);
        }
        s
    }

    fn text(&mut self, text: &str, style: Style) {
        if let Some(t) = self.table.as_mut() {
            t.cell.push_str(text);
            return;
        }
        self.segs.push(Seg {
            text: text.to_string(),
            style,
            link: self.link.clone(),
        });
    }

    /// Blank line between blocks (not at the top, not twice).
    fn start_block(&mut self, line: usize) {
        if self.gap && !self.out.lines.is_empty() {
            // The blank line belongs to the block above, so following the
            // editor lands on the block's first line.
            let above = self.out.lines.last().map_or(line, |l| l.source_line);
            let prefix = self.prefix(false);
            self.push_line(prefix, Vec::new(), None, above);
        }
        self.gap = false;
        self.block_line = line;
    }

    /// Prefix spans for the next line; `first` marks the first line of the
    /// innermost item (consumes its marker).
    fn prefix(&mut self, consume: bool) -> Vec<(String, Style)> {
        let last_item = self
            .containers
            .iter()
            .rposition(|c| matches!(c, Container::Item { .. }));
        let mut out = Vec::new();
        for (i, c) in self.containers.iter_mut().enumerate() {
            match c {
                Container::Quote(style) => out.push(("│ ".to_string(), *style)),
                Container::Footnote => out.push(("  ".to_string(), marker())),
                Container::Item {
                    marker: m,
                    width,
                    used,
                } => {
                    if Some(i) == last_item && !*used {
                        out.push((m.clone(), self::marker()));
                        if consume {
                            *used = true;
                        }
                    } else {
                        out.push((" ".repeat(*width), theme::text()));
                    }
                }
            }
        }
        out
    }

    fn push_line(
        &mut self,
        mut prefix: Vec<(String, Style)>,
        spans: Vec<(String, Style)>,
        fill: Option<Style>,
        line: usize,
    ) {
        prefix.extend(spans);
        self.out.lines.push(MdLine {
            spans: prefix,
            fill,
            source_line: line,
            links: Vec::new(),
        });
    }

    fn prefix_width(&self) -> usize {
        self.containers
            .iter()
            .map(|c| match c {
                Container::Quote(_) | Container::Footnote => 2,
                Container::Item { width, .. } => *width,
            })
            .sum()
    }

    /// Wraps the pending inline segments into lines.
    fn flush_inline(&mut self) {
        let segs = std::mem::take(&mut self.segs);
        if segs.is_empty() {
            return;
        }
        let avail = self.width.saturating_sub(self.prefix_width()).max(8);
        // Split into words (keeping their whitespace) with style and link.
        let mut words: Vec<Seg> = Vec::new();
        for s in segs {
            if s.text == "\n" {
                words.push(s);
                continue;
            }
            let mut cur = String::new();
            for c in s.text.chars() {
                if c == ' ' && !cur.is_empty() && !cur.ends_with(' ') {
                    words.push(Seg {
                        text: std::mem::take(&mut cur),
                        ..s.clone()
                    });
                }
                cur.push(c);
            }
            if !cur.is_empty() {
                words.push(Seg {
                    text: cur,
                    ..s.clone()
                });
            }
        }
        let mut lines: Vec<Vec<Seg>> = vec![Vec::new()];
        let mut used = 0;
        for w in words {
            if w.text == "\n" {
                lines.push(Vec::new());
                used = 0;
                continue;
            }
            let ww = w.text.width();
            if used > 0 && used + w.text.trim_end().width() > avail {
                lines.push(Vec::new());
                used = 0;
            }
            let w = if used == 0 {
                Seg {
                    text: w.text.trim_start().to_string(),
                    ..w
                }
            } else {
                w
            };
            // A word longer than the line is cut.
            let mut text = w.text.clone();
            while text.width() > avail {
                let mut cut = 0;
                let mut width = 0;
                for (i, c) in text.char_indices() {
                    width += c.width().unwrap_or(0);
                    if width > avail - used.min(avail) {
                        break;
                    }
                    cut = i + c.len_utf8();
                }
                let cut = cut.max(text.chars().next().map_or(1, char::len_utf8));
                lines.last_mut().expect("non-empty").push(Seg {
                    text: text[..cut].to_string(),
                    ..w.clone()
                });
                lines.push(Vec::new());
                used = 0;
                text = text[cut..].to_string();
            }
            used += text.width();
            let _ = ww;
            if !text.is_empty() {
                lines.last_mut().expect("non-empty").push(Seg { text, ..w });
            }
        }
        let line = self.block_line;
        for segs in lines {
            let prefix = self.prefix(true);
            let mut col: usize = prefix.iter().map(|(t, _)| t.width()).sum();
            let mut links = Vec::new();
            let mut spans = Vec::new();
            let n = segs.len();
            for (i, s) in segs.into_iter().enumerate() {
                let text = if i + 1 == n {
                    s.text.trim_end().to_string()
                } else {
                    s.text
                };
                let w = text.width();
                if let Some(target) = s.link {
                    // Merge with the previous piece of the same link.
                    match links.last_mut() {
                        Some((_, end, t)) if *end == col && *t == target => *end += w,
                        _ => links.push((col, col + w, target)),
                    }
                }
                col += w;
                spans.push((text, s.style));
            }
            self.push_line(prefix, spans, None, line);
            self.out.lines.last_mut().expect("pushed").links = links;
        }
    }

    fn rule(&mut self, line: usize) {
        self.start_block(line);
        let prefix = self.prefix(true);
        let w = self.width.saturating_sub(self.prefix_width());
        self.push_line(prefix, vec![("─".repeat(w), marker())], None, line);
        self.gap = true;
    }

    fn code_block(&mut self, lang: Option<String>, code: String) {
        let code = code.strip_suffix('\n').unwrap_or(&code).to_string();
        let kinds = lang
            .as_deref()
            .and_then(clycody_syntax::Lang::from_name)
            .and_then(clycody_syntax::Syntax::new)
            .map(|mut s| {
                let rope = Rope::from_str(&code);
                s.parse(&rope);
                s.highlights(&rope, 0..rope.len_chars())
            });
        let mut pos = 0;
        let bg = code_block();
        if !code.trim().is_empty() {
            let name = lang.as_deref().unwrap_or_default();
            let name = name.split([',', ' ', '{']).next().unwrap_or_default();
            self.out.code.push(CodeBlock {
                row: self.out.lines.len(),
                indent: self.prefix_width(),
                lang: name.to_string(),
                code: code.clone(),
            });
            let prefix = self.prefix(true);
            self.push_line(prefix, Vec::new(), Some(bg), self.block_line);
        }
        for (i, src) in code.split('\n').enumerate() {
            let mut spans: Vec<(String, Style)> = vec![(" ".to_string(), bg)];
            for c in src.chars() {
                let k = kinds.as_ref().and_then(|k| k.get(pos).copied().flatten());
                pos += 1;
                let style = k.map_or_else(theme::text, theme::syntax).patch(bg);
                let c = if c == '\t' { ' ' } else { c };
                match spans.last_mut() {
                    Some((t, s)) if *s == style => t.push(c),
                    _ => spans.push((c.to_string(), style)),
                }
            }
            pos += 1; // the newline
            let prefix = self.prefix(true);
            self.push_line(prefix, spans, Some(bg), self.block_line + i + 1);
        }
        self.gap = true;
    }

    fn table(&mut self, t: TableState) {
        let cols = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let mut widths = vec![1usize; cols];
        for row in &t.rows {
            for (i, c) in row.iter().enumerate() {
                widths[i] = widths[i].max(c.width());
            }
        }
        let border = |l: &str, m: &str, r: &str| {
            let mut s = l.to_string();
            for (i, w) in widths.iter().enumerate() {
                s.push_str(&"─".repeat(w + 2));
                s.push_str(if i + 1 == cols { r } else { m });
            }
            s
        };
        let line = t.source_line;
        let p = self.prefix(true);
        self.push_line(p, vec![(border("┌", "┬", "┐"), marker())], None, line);
        for (r, row) in t.rows.iter().enumerate() {
            let header = r < t.header_rows;
            let mut spans = vec![("│".to_string(), marker())];
            for (i, w) in widths.iter().enumerate() {
                let cell = row.get(i).map_or("", String::as_str);
                let pad = w - cell.width();
                let (left, right) = match t.aligns.get(i) {
                    Some(Alignment::Right) => (pad, 0),
                    Some(Alignment::Center) => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                let style = if header {
                    theme::text().add_modifier(Modifier::BOLD)
                } else {
                    theme::text()
                };
                spans.push((
                    format!(" {}{}{} ", " ".repeat(left), cell, " ".repeat(right)),
                    style,
                ));
                spans.push(("│".to_string(), marker()));
            }
            let p = self.prefix(true);
            self.push_line(p, spans, None, line + r + usize::from(r >= t.header_rows));
            if header && r + 1 == t.header_rows {
                let p = self.prefix(true);
                self.push_line(p, vec![(border("├", "┼", "┤"), marker())], None, line);
            }
        }
        let p = self.prefix(true);
        self.push_line(p, vec![(border("└", "┴", "┘"), marker())], None, line);
        self.gap = true;
    }

    fn event(&mut self, ev: Event<'_>, offset: usize) {
        let line = self.source_line(offset);
        match ev {
            Event::Start(tag) => self.start(tag, line),
            Event::End(tag) => self.end(tag),
            Event::Text(_) if self.metadata => {}
            Event::Text(t) => {
                if let Some((_, code)) = self.code.as_mut() {
                    code.push_str(&t);
                } else {
                    let style = self.inline_style();
                    self.text(&t, style);
                }
            }
            Event::Code(t) => {
                let style = if self.link.is_some() {
                    code_inline().patch(link_style())
                } else {
                    code_inline()
                };
                self.text(&t, style);
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => self.text(&t, code_inline()),
            Event::Html(t) | Event::InlineHtml(t) => {
                let t = t.trim_end_matches('\n');
                // Comments are invisible on GitHub too.
                if !t.trim_start().starts_with("<!--") {
                    self.text(t, marker());
                }
            }
            Event::FootnoteReference(name) => self.text(&format!("[{name}]"), marker()),
            Event::SoftBreak => {
                let style = self.inline_style();
                self.text(" ", style);
            }
            Event::HardBreak => self.text("\n", theme::text()),
            Event::Rule => self.rule(line),
            Event::TaskListMarker(done) => {
                let mark = if done { "☑ " } else { "☐ " };
                if let Some(Container::Item { marker, width, .. }) = self.containers.last_mut() {
                    *marker = mark.to_string();
                    *width = 2;
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>, line: usize) {
        match tag {
            Tag::Paragraph => self.start_block(line),
            Tag::Heading { level, .. } => {
                self.start_block(line);
                self.heading = Some(level);
            }
            Tag::BlockQuote(kind) => {
                self.start_block(line);
                let style = kind.map_or(marker(), |k| alert(k).1);
                self.containers.push(Container::Quote(style));
                if let Some(k) = kind {
                    let (label, style) = alert(k);
                    let prefix = self.prefix(true);
                    self.push_line(prefix, vec![(label.to_string(), style)], None, line);
                }
            }
            Tag::CodeBlock(kind) => {
                self.start_block(line);
                let lang = match kind {
                    CodeBlockKind::Fenced(info) if !info.is_empty() => Some(info.to_string()),
                    _ => None,
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(start) => {
                if self.lists.is_empty() {
                    self.start_block(line);
                }
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush_inline();
                let depth = self.lists.len().saturating_sub(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => format!("{} ", ["•", "◦", "▪"][depth % 3]),
                };
                let width = marker.width();
                self.containers.push(Container::Item {
                    marker,
                    width,
                    used: false,
                });
                self.block_line = line;
                self.gap = false;
            }
            Tag::FootnoteDefinition(name) => {
                self.start_block(line);
                let prefix = self.prefix(true);
                self.push_line(prefix, vec![(format!("[{name}]:"), marker())], None, line);
                self.containers.push(Container::Footnote);
            }
            Tag::Table(aligns) => {
                self.start_block(line);
                self.table = Some(TableState {
                    aligns,
                    source_line: line,
                    ..Default::default()
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    t.cell.clear();
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.link = Some(dest_url.to_string()),
            Tag::Image { .. } => {
                self.image = true;
                self.text("🖼 ", marker());
            }
            Tag::HtmlBlock => self.start_block(line),
            Tag::MetadataBlock(_) => self.metadata = true,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.flush_inline();
                self.gap = true;
            }
            TagEnd::Heading(level) => {
                let text: String = self.segs.iter().map(|s| s.text.as_str()).collect();
                let row = self.out.lines.len();
                self.out.anchors.push((slug(&text), row));
                self.flush_inline();
                self.heading = None;
                let w = self.width.saturating_sub(self.prefix_width());
                let rule = match level {
                    HeadingLevel::H1 => Some("━"),
                    HeadingLevel::H2 => Some("─"),
                    _ => None,
                };
                if let Some(r) = rule {
                    let prefix = self.prefix(true);
                    let line = self.block_line;
                    self.push_line(
                        prefix,
                        vec![(
                            r.repeat(w),
                            heading_style(level).remove_modifier(Modifier::BOLD),
                        )],
                        None,
                        line,
                    );
                }
                self.gap = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush_inline();
                self.containers.pop();
                self.gap = true;
            }
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    self.code_block(lang, code);
                }
            }
            TagEnd::List(_) => {
                self.flush_inline();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.gap = true;
                }
            }
            TagEnd::Item => {
                self.flush_inline();
                // An empty item still shows its marker.
                if let Some(Container::Item { used: false, .. }) = self.containers.last() {
                    let prefix = self.prefix(true);
                    let line = self.block_line;
                    self.push_line(prefix, Vec::new(), None, line);
                }
                self.containers.pop();
                self.gap = false;
            }
            TagEnd::FootnoteDefinition => {
                self.flush_inline();
                self.containers.pop();
                self.gap = true;
            }
            TagEnd::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    let cell = std::mem::take(&mut t.cell);
                    if let Some(row) = t.rows.last_mut() {
                        row.push(cell.trim().to_string());
                    }
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.header_rows = t.rows.len();
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.table(t);
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = None,
            TagEnd::Image => self.image = false,
            TagEnd::HtmlBlock => {
                self.flush_inline();
                self.gap = true;
            }
            TagEnd::MetadataBlock(_) => self.metadata = false,
            _ => {}
        }
    }
}

/// Renders `source` for a `width`-cell wide pane.
pub fn render(source: &str, width: usize) -> Rendered {
    let mut line_starts = vec![0];
    line_starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
    let mut b = Builder {
        width: width.max(10),
        out: Rendered::default(),
        line_starts,
        source,
        containers: Vec::new(),
        lists: Vec::new(),
        bold: 0,
        italic: 0,
        strike: 0,
        link: None,
        image: false,
        heading: None,
        segs: Vec::new(),
        code: None,
        table: None,
        block_line: 0,
        gap: false,
        metadata: false,
    };
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    for (ev, range) in Parser::new_ext(b.source, options).into_offset_iter() {
        b.event(ev, range.start);
    }
    b.flush_inline();
    let widths = b.out.lines.iter().map(|l| l.text().trim_end().width());
    b.out.width = widths.max().unwrap_or(0);
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(r: &Rendered) -> Vec<String> {
        r.lines
            .iter()
            .map(|l| l.text().trim_end().to_string())
            .collect()
    }

    #[test]
    fn blocks_and_inlines() {
        let src = "# Title\n\nSome **bold** and `code` text.\n\n## Sub\n\n> quoted\n\n---\n";
        let r = render(src, 30);
        let t = texts(&r);
        assert_eq!(t[0], "Title");
        assert!(t[1].starts_with("━━━"), "{t:?}");
        assert_eq!(t[3], "Some bold and code text.");
        assert_eq!(t[5], "Sub");
        assert_eq!(t[8], "│ quoted");
        assert!(t[10].starts_with("───"));
        let bold = r.lines[3].spans.iter().find(|(s, _)| s == "bold").unwrap();
        assert!(bold.1.add_modifier.contains(Modifier::BOLD));
        assert!(
            r.lines[3]
                .spans
                .iter()
                .any(|(s, st)| s == "code" && *st == code_inline())
        );
        assert_eq!(r.lines[8].source_line, 6);
        assert_eq!(r.anchor("#sub"), Some(5));
        assert_eq!(r.row_of_source(4), 5);
    }

    #[test]
    fn wrapping_keeps_words_and_links() {
        let r = render("one two three [four five](https://x.y) six", 12);
        let t = texts(&r);
        assert_eq!(t, ["one two", "three four", "five six"]);
        assert_eq!(r.link_at(1, 6), Some("https://x.y"));
        assert_eq!(r.link_at(1, 5), None, "the space before is not part of it");
        assert_eq!(r.link_at(2, 0), Some("https://x.y"));
        assert_eq!(r.link_at(2, 5), None);
        let long = render("abcdefghijklmnopqrstuvwxyz", 10);
        assert_eq!(texts(&long), ["abcdefghij", "klmnopqrst", "uvwxyz"]);
    }

    #[test]
    fn lists_tasks_and_nesting() {
        let src = "- a\n- b\n  - c\n    long text here\n1. x\n2. y\n\n- [ ] todo\n- [x] done\n";
        let t = texts(&render(src, 40));
        assert_eq!(t[0], "• a");
        assert_eq!(t[1], "• b");
        assert_eq!(t[2], "  ◦ c long text here");
        assert!(
            t.contains(&"1. x".to_string()) && t.contains(&"2. y".to_string()),
            "{t:?}"
        );
        assert!(
            t.contains(&"☐ todo".to_string()) && t.contains(&"☑ done".to_string()),
            "{t:?}"
        );
        let wrapped = texts(&render("- one two three four", 12));
        assert_eq!(
            wrapped,
            ["• one two", "  three four"],
            "continuation lines indent"
        );
    }

    #[test]
    fn code_blocks_are_highlighted() {
        let r = render("```rust\nfn main() {}\n```\n\n```\nplain\n```", 30);
        let t = texts(&r);
        assert_eq!(t[..2], ["", " fn main() {}"], "a heading, then the code");
        assert_eq!(r.lines[1].fill, Some(code_block()));
        let keyword = r.lines[1].spans.iter().find(|(s, _)| s == "fn").unwrap();
        assert_ne!(keyword.1.fg, theme::text().fg, "keywords are coloured");
        assert_eq!(r.lines[1].source_line, 1);
        assert_eq!(t[4], " plain");
        let blocks: Vec<_> = r.code.iter().map(|c| (c.row, &*c.lang, &*c.code)).collect();
        assert_eq!(blocks, [(0, "rust", "fn main() {}"), (3, "", "plain")]);
        // As written: with its tabs, and without the marks of the quote.
        let r = render("> ```make,x\n> a:\n> \tb\n> ```\n\n```\n```\n", 30);
        assert_eq!(r.code.len(), 1, "nothing to copy in an empty one");
        let c = &r.code[0];
        assert_eq!((c.indent, &*c.lang, &*c.code), (2, "make", "a:\n\tb"));
    }

    #[test]
    fn tables_and_code_keep_their_width() {
        let src = "| Name | Value |\n|:-----|------:|\n| a | 1 |\n| long name here | 22 |\n";
        let t = texts(&render(src, 60));
        assert_eq!(t[0], "┌────────────────┬───────┐");
        assert_eq!(t[1], "│ Name           │ Value │");
        assert_eq!(t[2], "├────────────────┼───────┤");
        assert_eq!(t[3], "│ a              │     1 │");
        assert_eq!(t[5], "└────────────────┴───────┘");
        let narrow = render(src, 20);
        assert_eq!(texts(&narrow), t);
        assert_eq!(narrow.width, 26);
        let code = format!("text that wraps here\n\n```\n{}\n```\n", "x".repeat(40));
        let r = render(&code, 12);
        assert_eq!(r.width, 41, "a margin and the code");
        assert!(texts(&r)[..2].iter().all(|l| l.width() <= 12));
    }

    #[test]
    fn alerts_images_html_and_front_matter() {
        let src = "---\ntitle: x\n---\n\n> [!WARNING]\n> careful\n\n![logo](a.png) <!-- hidden -->\n\n<div>raw</div>\n";
        let t = texts(&render(src, 40));
        assert_eq!(t[0], "│ ⚠ Warning", "front matter is skipped: {t:?}");
        assert_eq!(t[1], "│ careful");
        assert!(t.iter().any(|l| l == "🖼 logo"), "{t:?}");
        assert!(!t.iter().any(|l| l.contains("hidden")));
        assert!(t.iter().any(|l| l == "<div>raw</div>"));
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Install & update"), "install--update");
        assert_eq!(
            slug(" Keys (default `cua` preset) "),
            "keys-default-cua-preset"
        );
    }
}
