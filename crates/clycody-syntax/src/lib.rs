//! clycody-syntax: tree-sitter parsing and highlighting.
//!
//! - [`Lang`] detects a language from a path; each grammar is a Cargo feature
//!   (`lang-rust`, `lang-python`, …) so builds only compile what they need.
//! - [`Syntax`] owns a parser and the latest tree for one document. Feed it
//!   edits ([`input_edits`]) so re-parses are incremental, or
//!   [`Syntax::invalidate`] to force a full parse.
//! - [`Syntax::highlights`] runs the language's highlight query over a char
//!   range only (what is on screen) and returns one [`Highlight`] per char.

mod lang;

use std::ops::Range;

use clycody_core::Edit;
use ropey::Rope;
use tree_sitter::{InputEdit, Node, Parser, Point, QueryCursor, StreamingIterator, Tree};

pub use lang::Lang;

/// Highlight classes, coarse enough for a terminal palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Highlight {
    /// Keywords and storage modifiers.
    Keyword,
    /// Function and method names.
    Function,
    /// Macros.
    Macro,
    /// Types, constructors, modules.
    Type,
    /// String and char literals.
    String,
    /// Escape sequences inside strings.
    Escape,
    /// Numbers.
    Number,
    /// Constants and booleans.
    Constant,
    /// Comments.
    Comment,
    /// Fields and properties.
    Property,
    /// Built-in variables (`self`, `this`).
    Builtin,
    /// Operators.
    Operator,
    /// Brackets, delimiters.
    Punctuation,
    /// Attributes / decorators.
    Attribute,
    /// Labels and lifetimes.
    Label,
    /// Markup tags.
    Tag,
}

impl Highlight {
    /// Maps a tree-sitter capture name (`function.method`, `string.escape`…).
    pub fn from_capture(name: &str) -> Option<Self> {
        let mut parts = name.split('.');
        let head = parts.next()?;
        let sub = parts.next();
        Some(match (head, sub) {
            ("function", Some("macro")) => Self::Macro,
            ("function" | "method", _) => Self::Function,
            (
                "keyword" | "conditional" | "repeat" | "include" | "exception" | "storageclass",
                _,
            ) => Self::Keyword,
            ("type" | "constructor" | "module" | "namespace", _) => Self::Type,
            ("string", Some("escape" | "special")) | ("escape", _) => Self::Escape,
            ("string" | "character" | "char", _) => Self::String,
            ("number" | "float", _) => Self::Number,
            ("constant" | "boolean", _) => Self::Constant,
            ("comment", _) => Self::Comment,
            ("property" | "field", _) => Self::Property,
            ("variable", Some("builtin")) => Self::Builtin,
            ("operator", _) => Self::Operator,
            ("punctuation", _) => Self::Punctuation,
            ("attribute" | "decorator", _) => Self::Attribute,
            ("label" | "lifetime", _) => Self::Label,
            ("tag", _) => Self::Tag,
            _ => return None,
        })
    }
}

/// Parser + latest tree for one document.
pub struct Syntax {
    lang: Lang,
    parser: Parser,
    tree: Option<Tree>,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("lang", &self.lang)
            .field("parsed", &self.tree.is_some())
            .finish()
    }
}

impl Syntax {
    /// Syntax support for `lang`, or `None` if its grammar/query fails to load.
    pub fn new(lang: Lang) -> Option<Self> {
        let config = lang.config()?;
        let mut parser = Parser::new();
        parser.set_language(&config.language).ok()?;
        Some(Self {
            lang,
            parser,
            tree: None,
        })
    }

    /// Language.
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Whether a tree is available.
    pub fn is_parsed(&self) -> bool {
        self.tree.is_some()
    }

    /// Applies edits to the current tree so the next parse is incremental.
    pub fn edit(&mut self, edits: &[InputEdit]) {
        if let Some(tree) = self.tree.as_mut() {
            for e in edits {
                tree.edit(e);
            }
        }
    }

    /// Drops the tree; the next [`parse`](Self::parse) starts from scratch.
    pub fn invalidate(&mut self) {
        self.tree = None;
    }

    /// (Re-)parses `rope`, reusing the edited tree when there is one.
    pub fn parse(&mut self, rope: &Rope) {
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= rope.len_bytes() {
                return &[];
            }
            let (chunk, start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        };
        let tree = self
            .parser
            .parse_with_options(&mut read, self.tree.as_ref(), None);
        self.tree = tree;
    }

    /// Highlight of every char in `chars` (clamped to the document); `None`
    /// means default text. Nested captures win over enclosing ones.
    pub fn highlights(&self, rope: &Rope, chars: Range<usize>) -> Vec<Option<Highlight>> {
        let end = chars.end.min(rope.len_chars());
        let start = chars.start.min(end);
        let mut out = vec![None; end - start];
        let (Some(tree), Some(config)) = (self.tree.as_ref(), self.lang.config()) else {
            return out;
        };
        let (start_byte, end_byte) = (rope.char_to_byte(start), rope.char_to_byte(end));
        let mut span_len = vec![usize::MAX; out.len()];
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(start_byte..end_byte);
        let text = |node: Node<'_>| {
            let r = node.byte_range();
            rope.byte_slice(r.start.min(rope.len_bytes())..r.end.min(rope.len_bytes()))
                .chunks()
                .map(str::as_bytes)
        };
        let mut captures = cursor.captures(&config.query, tree.root_node(), text);
        while let Some((m, idx)) = captures.next() {
            let cap = m.captures()[*idx];
            let Some(kind) = config.kinds[cap.index as usize] else {
                continue;
            };
            let r = cap.node.byte_range();
            let len = r.end - r.start;
            let (a, b) = (r.start.max(start_byte), r.end.min(end_byte));
            if a >= b {
                continue;
            }
            let (ca, cb) = (rope.byte_to_char(a) - start, rope.byte_to_char(b) - start);
            for i in ca..cb.min(out.len()) {
                // Inner (shorter) captures override; equal spans keep the first pattern.
                if len < span_len[i] {
                    out[i] = Some(kind);
                    span_len[i] = len;
                }
            }
        }
        out
    }
}

/// Converts char-based edits (applied in order, as in
/// [`DocumentBuffer::apply`](clycody_core::DocumentBuffer::apply)) into
/// tree-sitter edits. `before` is the text before the first edit.
pub fn input_edits(before: &Rope, edits: &[Edit]) -> Vec<InputEdit> {
    let mut rope = before.clone();
    let mut out = Vec::with_capacity(edits.len());
    for e in edits {
        let len = rope.len_chars();
        let (s, oe) = (e.range.start.min(len), e.range.end.min(len));
        let start_byte = rope.char_to_byte(s);
        let old_end_byte = rope.char_to_byte(oe);
        let start_position = point(&rope, start_byte);
        let old_end_position = point(&rope, old_end_byte);
        rope.remove(s..oe);
        rope.insert(s, &e.text);
        let new_end_byte = start_byte + e.text.len();
        let new_end_position = point(&rope, new_end_byte);
        out.push(InputEdit {
            start_byte,
            old_end_byte,
            new_end_byte,
            start_position,
            old_end_position,
            new_end_position,
        });
    }
    out
}

fn point(rope: &Rope, byte: usize) -> Point {
    let line = rope.byte_to_line(byte);
    Point {
        row: line,
        column: byte - rope.line_to_byte(line),
    }
}

#[cfg(test)]
mod tests;
