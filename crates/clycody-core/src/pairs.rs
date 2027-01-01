//! Typing brackets, quotes and tags: the closing half comes by itself.
//!
//! Every function returns `None` when the key should do what it always does.
//! A [`Change`] without edits only moves the cursor.

use crate::bracket::closer;
use crate::buffer::DocumentBuffer;
use crate::cursor::Selection;
use crate::edit::{CharRange, Edit};
use crate::ops::Change;

/// HTML elements that have no closing tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
/// Elements whose content is not markup.
const RAW: &[&str] = &["script", "style"];
/// Longest tag looked at when it ends.
const MAX_TAG: usize = 4_000;

/// What is known about the place of the cursor.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    /// Quotes that come in pairs in the language.
    pub quotes: &'a str,
    /// Letters that may stand before a string (`f"…"`).
    pub prefixes: &'a str,
    /// Inside a string.
    pub string: bool,
    /// Inside a comment.
    pub comment: bool,
    /// Tags are closed here.
    pub tags: bool,
    /// A line ending in `:` opens a block.
    pub colon: bool,
    /// Indentation of the line with the bracket that is open here.
    pub opener_indent: Option<&'a str>,
}

fn change(edits: Vec<Edit>, selection: Selection) -> Option<Change> {
    Some(Change { edits, selection })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A closing half may go before `next`.
fn room(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_whitespace() || ")]},;:<>".contains(c))
}

/// Types `c`.
pub fn typed(buf: &DocumentBuffer, sel: Selection, c: char, at: Context<'_>) -> Option<Change> {
    let close = match closer(c) {
        Some(close) => Some(close),
        None => at.quotes.contains(c).then_some(c),
    };
    if !sel.is_empty() {
        let (r, close) = (sel.range(), close?);
        // From the end, so the first does not move the second.
        let edits = vec![
            Edit::insert(r.end, close.to_string()),
            Edit::insert(r.start, c.to_string()),
        ];
        return change(edits, Selection::new(sel.anchor + 1, sel.head + 1));
    }
    let pos = sel.head;
    let next = buf.char_at(pos);
    let before = pos.checked_sub(1).and_then(|p| buf.char_at(p));
    let step_over = || change(Vec::new(), Selection::point(pos + 1));
    match c {
        ')' | ']' | '}' => match next == Some(c) && !wanted(buf, pos, c) {
            true => step_over(),
            false => dedent(buf, pos, c, at),
        },
        '>' if at.tags && !at.string && !at.comment => end_tag(buf, pos),
        '/' if at.tags && !at.string && !at.comment => close_tag(buf, pos),
        _ => {
            let close = close?;
            let quote = close == c;
            if quote && next == Some(c) && (at.string || before == Some(c)) {
                return step_over();
            }
            let fits = !quote || (!at.string && !at.comment && quote_fits(buf, pos, c, at));
            if !fits || !room(next) {
                return None;
            }
            let pair = Edit::insert(pos, format!("{c}{close}"));
            change(vec![pair], Selection::point(pos + 1))
        }
    }
}

/// A quote at `pos` opens a string: it is no apostrophe and no closing quote.
fn quote_fits(buf: &DocumentBuffer, pos: usize, c: char, at: Context<'_>) -> bool {
    let (line, col) = buf.char_to_line_col(pos);
    let before: Vec<char> = buf.line_text(line).chars().take(col).collect();
    let word = before.iter().rev().take_while(|c| is_word(**c));
    let prefix = word.clone().count() <= 2 && word.clone().all(|c| at.prefixes.contains(*c));
    let free = word.clone().count() == 0 || prefix;
    free && !before.last().is_some_and(|b| *b == c || *b == '\\')
}

/// Whether the line still lacks a `close`: then typing one adds it, although
/// there is one at the cursor already.
fn wanted(buf: &DocumentBuffer, pos: usize, close: char) -> bool {
    let line = buf.line_text(buf.char_to_line(pos));
    let count = |want: fn(char, char) -> bool| line.chars().filter(|c| want(*c, close)).count();
    count(|c, close| closer(c) == Some(close)) > count(|c, close| c == close)
}

/// A closing bracket typed first on its line goes back to where it was opened.
fn dedent(buf: &DocumentBuffer, pos: usize, c: char, at: Context<'_>) -> Option<Change> {
    let (line, col) = buf.char_to_line_col(pos);
    let before: String = buf.line_text(line).chars().take(col).collect();
    let indent = at.opener_indent?;
    if before.is_empty() || before == indent || !before.chars().all(char::is_whitespace) {
        return None;
    }
    let text = format!("{indent}{c}");
    let start = pos - col;
    let end = start + text.chars().count();
    let edit = Edit::replace(CharRange::new(start, pos), text);
    change(vec![edit], Selection::point(end))
}

/// Enter: a new line indented like this one, one `unit` deeper after an
/// opening bracket. Between the two halves of a pair, the second goes to a
/// line of its own.
pub fn enter(buf: &DocumentBuffer, sel: Selection, unit: &str, at: Context<'_>) -> Option<Change> {
    if !sel.is_empty() || at.string || at.comment {
        return None;
    }
    let (line, col) = buf.char_to_line_col(sel.head);
    let text: Vec<char> = buf.line_text(line).chars().collect();
    let (before, after) = text.split_at(col.min(text.len()));
    let indent: String = before.iter().take_while(|c| c.is_whitespace()).collect();
    let last = before.iter().rev().find(|c| !c.is_whitespace()).copied()?;
    let close = closer(last);
    let after = after.iter().collect::<String>();
    let splits = match close {
        Some(close) => after.trim_start().starts_with(close),
        None => at.tags && last == '>' && after.starts_with("</") && ends_with_opening_tag(before),
    };
    if !splits && close.is_none() && !(at.colon && last == ':') {
        return None;
    }
    let mut new = format!("\n{indent}{unit}");
    let cursor = sel.head + new.chars().count();
    let blanks = after.chars().take_while(|c| c.is_whitespace()).count();
    if splits {
        new.push_str(&format!("\n{indent}"));
    }
    let edit = Edit::replace(CharRange::new(sel.head, sel.head + blanks), new);
    change(vec![edit], Selection::point(cursor))
}

/// `<a>|`, and not `</a>|` or `<a/>|`.
fn ends_with_opening_tag(before: &[char]) -> bool {
    let text: String = before.iter().collect();
    let tag = text.rfind('<').map(|i| &text[i + 1..]);
    tag.is_some_and(|t| !t.starts_with('/') && !t.ends_with("/>"))
}

/// Backspace between the two halves of an empty pair deletes both.
pub fn backspace(buf: &DocumentBuffer, sel: Selection, quotes: &str) -> Option<Change> {
    let pos = sel.head;
    let before = buf.char_at(pos.checked_sub(1)?)?;
    let after = buf.char_at(pos)?;
    let pair = closer(before) == Some(after) || (before == after && quotes.contains(before));
    if !pair || !sel.is_empty() {
        return None;
    }
    let both = Edit::delete(CharRange::new(pos - 1, pos + 1));
    change(vec![both], Selection::point(pos - 1))
}

// ----- tags ---------------------------------------------------------------

/// Name at the start of a tag's text; `None` if it is not one.
fn tag_name(text: &str) -> Option<&str> {
    let end = text.find(|c: char| !c.is_alphanumeric() && !"-_:.".contains(c));
    let name = &text[..end.unwrap_or(text.len())];
    name.starts_with(char::is_alphabetic).then_some(name)
}

/// Where the tag that starts `text` ends, skipping quotes and `{…}`.
fn tag_end(text: &str) -> Option<usize> {
    let (mut quote, mut depth) = (None, 0usize);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') => depth = depth.saturating_sub(1),
            (None, '>') if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// `>` typed at the end of an opening tag: adds the closing one.
fn end_tag(buf: &DocumentBuffer, pos: usize) -> Option<Change> {
    let before = buf.slice(CharRange::new(pos.saturating_sub(MAX_TAG), pos));
    // The nearest `<` whose tag is still open here.
    let opens = |i: &usize| {
        let word = before[..*i].chars().next_back().is_some_and(is_word);
        !word && tag_name(&before[i + 1..]).is_some()
    };
    let starts = before.rmatch_indices('<').map(|(i, _)| i);
    let start = starts.take(50).find(opens)?;
    let text = &before[start + 1..];
    let name = tag_name(text)?;
    // With `>` added the tag must end there, not inside quotes or braces.
    let whole = format!("{text}>");
    let ends = tag_end(&whole) == Some(text.len());
    if !ends || text.ends_with(['/', '?', '-']) || VOID.contains(&name.to_lowercase().as_str()) {
        return None;
    }
    let close = format!("</{name}>");
    let next = CharRange::new(pos, (pos + close.chars().count()).min(buf.len_chars()));
    if buf.slice(next) == close {
        return None;
    }
    let edit = Edit::insert(pos, format!(">{close}"));
    change(vec![edit], Selection::point(pos + 1))
}

/// `/` typed after `<`: closes the innermost open element, or steps over its
/// closing tag if that comes next.
fn close_tag(buf: &DocumentBuffer, pos: usize) -> Option<Change> {
    let start = pos.checked_sub(1)?;
    if buf.char_at(start) != Some('<') || !room(buf.char_at(pos)) {
        return None;
    }
    let name = open_tag(&buf.slice(CharRange::new(0, start)))?;
    let close = format!("</{name}>");
    let len = close.chars().count();
    let next = CharRange::new(pos, (pos + len).min(buf.len_chars()));
    let edit = match buf.slice(next) == close {
        true => Edit::delete(CharRange::new(start, pos)),
        false => Edit::insert(pos, &close[1..]),
    };
    change(vec![edit], Selection::point(start + len))
}

/// The innermost element of `text` that is still open at its end.
fn open_tag(text: &str) -> Option<String> {
    let mut open: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        let word = rest[..i].chars().next_back().is_some_and(is_word);
        let tag = &rest[i + 1..];
        rest = tag;
        // Comments and code of a template.
        let skip = [("!--", "-->"), ("?", "?>"), ("%", "%>")];
        if let Some((_, end)) = skip.iter().find(|(start, _)| tag.starts_with(start)) {
            rest = tag.find(end).map_or("", |e| &tag[e + end.len()..]);
            continue;
        }
        if let Some(name) = tag.strip_prefix('/').and_then(tag_name) {
            if let Some(at) = open.iter().rposition(|o| *o == name) {
                open.truncate(at);
            }
            continue;
        }
        // `a<b` is a comparison, or a type with parameters. Text right
        // before a tag is common in markup, though: `Hello<b>`.
        let (Some(name), Some(end)) = (tag_name(tag), tag_end(tag)) else {
            continue;
        };
        if word && !tag[end..].contains(&format!("</{name}>")) && open.is_empty() {
            continue;
        }
        rest = &tag[end + 1..];
        if tag[..end].ends_with('/') || VOID.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        if RAW.contains(&name) {
            let close = format!("</{name}>");
            if let Some(e) = rest.find(&close) {
                rest = &rest[e + close.len()..];
                continue;
            }
        }
        open.push(name);
    }
    open.last().map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocId;

    const AT: Context<'static> = Context {
        quotes: "\"'",
        prefixes: "",
        string: false,
        comment: false,
        tags: false,
        colon: false,
        opener_indent: None,
    };
    const TAGS: Context<'static> = Context { tags: true, ..AT };

    /// Applies `f` at the `|` of `text`; the result has one at the cursor.
    fn run(text: &str, f: impl Fn(&DocumentBuffer, Selection) -> Option<Change>) -> Option<String> {
        let head = text.chars().position(|c| c == '|').unwrap();
        let mut buf = DocumentBuffer::from_text(DocId(1), &text.replacen('|', "", 1));
        let c = f(&buf, Selection::point(head))?;
        buf.apply(crate::EditSource::User, c.edits).unwrap();
        let mut out: Vec<char> = buf.text().chars().collect();
        out.insert(c.selection.head, '|');
        Some(out.into_iter().collect())
    }

    fn typ(text: &str, c: char, at: Context<'_>) -> Option<String> {
        run(text, |b, s| typed(b, s, c, at))
    }

    fn check(at: Context<'_>, cases: &[(&str, char, Option<&str>)]) {
        for (text, c, want) in cases {
            assert_eq!(typ(text, *c, at).as_deref(), *want, "{text} {c}");
        }
    }

    #[test]
    fn brackets() {
        check(
            AT,
            &[
                ("f|", '(', Some("f(|)")),
                ("f(|)", '[', Some("f([|])")),
                ("f|x", '(', None),
                ("f(|)", ')', Some("f()|")),
                // One is missing on this line: add it.
                ("f(g(|)", ')', None),
                ("f(g()|)", ')', Some("f(g())|")),
                ("|)", ')', Some(")|")),
            ],
        );
    }

    #[test]
    fn quotes() {
        check(
            AT,
            &[
                ("x = |", '"', Some("x = \"|\"")),
                ("x = \"|\"", '"', Some("x = \"\"|")),
                ("don|", '\'', None),
                ("\"\"|", '"', None),
                ("\\|", '"', None),
                ("f|", '"', None),
                ("x = |", '`', None),
            ],
        );
        let py = Context {
            prefixes: "rfbu",
            ..AT
        };
        check(py, &[("f|", '"', Some("f\"|\"")), ("of|x", '"', None)]);
        let string = Context { string: true, ..AT };
        check(
            string,
            &[("\"a|\"", '"', Some("\"a\"|")), ("\"a |\"", '\'', None)],
        );
    }

    #[test]
    fn selections_are_wrapped() {
        let buf = DocumentBuffer::from_text(DocId(1), "a bc d");
        let c = typed(&buf, Selection::new(2, 4), '(', AT).unwrap();
        assert_eq!(c.selection, Selection::new(3, 5));
        let mut buf = buf;
        buf.apply(crate::EditSource::User, c.edits).unwrap();
        assert_eq!(buf.text(), "a (bc) d");
        assert!(typed(&buf, Selection::new(2, 4), 'x', AT).is_none());
    }

    #[test]
    fn enter_and_backspace() {
        let go = |t: &str, at| run(t, |b, s| enter(b, s, "    ", at));
        let cases = [
            ("  f {|}", Some("  f {\n      |\n  }")),
            ("f([|", Some("f([\n    |")),
            ("f(|) {", Some("f(\n    |\n) {")),
            ("a|", None),
            ("x:|", None),
        ];
        for (text, want) in cases {
            assert_eq!(go(text, AT).as_deref(), want, "{text}");
        }
        let colon = Context { colon: true, ..AT };
        assert_eq!(go("if x:|", colon).as_deref(), Some("if x:\n    |"));
        assert_eq!(go("<p>|</p>", TAGS).as_deref(), Some("<p>\n    |\n</p>"));
        assert_eq!(go("<p></p>|</b>", TAGS), None);
        let back = |t: &str| run(t, |b, s| backspace(b, s, "\""));
        assert_eq!(back("f(|)").as_deref(), Some("f|"));
        assert_eq!(back("\"|\"").as_deref(), Some("|"));
        assert_eq!(back("(|]"), None);
        assert_eq!(back("|"), None);
    }

    #[test]
    fn a_closing_bracket_goes_back_to_its_opener() {
        let at = Context {
            opener_indent: Some("  "),
            ..AT
        };
        check(
            at,
            &[
                ("  f {\n      |", '}', Some("  f {\n  }|")),
                ("  f {\n  |", '}', None),
                ("  f { a |", '}', None),
            ],
        );
    }

    #[test]
    fn tags_get_their_closing_half() {
        check(
            TAGS,
            &[
                ("<div|", '>', Some("<div>|</div>")),
                ("<a href=\"x>y\" b|", '>', Some("<a href=\"x>y\" b>|</a>")),
                (
                    "<My.Box on={() => 1}|",
                    '>',
                    Some("<My.Box on={() => 1}>|</My.Box>"),
                ),
                ("<b on={() =|", '>', None),
                ("<br|", '>', None),
                ("<br /|", '>', None),
                ("</p|", '>', None),
                ("<!-- a --|", '>', None),
                ("Array<string|", '>', None),
                ("a < b |", '>', None),
                ("<p|</p>", '>', None),
                ("<ul><li>a</li><|", '/', Some("<ul><li>a</li></ul>|")),
                (
                    "<p>a<br>b<i x='>'>c<|",
                    '/',
                    Some("<p>a<br>b<i x='>'>c</i>|"),
                ),
                ("<!-- <p> --><?= '<b>' ?><|", '/', None),
                (
                    "<p><script>a<b</script><|",
                    '/',
                    Some("<p><script>a<b</script></p>|"),
                ),
                ("a <|", '/', None),
                ("<p><b>a<|</b></p>", '/', Some("<p><b>a</b>|</p>")),
                ("<p><b>a</b><|</p>", '/', Some("<p><b>a</b></p>|")),
            ],
        );
        check(AT, &[("<div|", '>', None)]);
    }
}
