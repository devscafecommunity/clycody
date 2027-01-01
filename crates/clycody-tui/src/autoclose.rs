//! Closing brackets, quotes and tags while typing: what the rules in
//! [`clycody_core::pairs`] need to know about the document.

use clycody_core::ops::Change;
use clycody_core::pairs::{self, Context};
use clycody_core::{DocId, Selection};
use clycody_layout::Key;
use clycody_syntax::{Highlight, Lang};

use crate::app::App;
use crate::input::KeyInput;

/// Files without a language of their own that hold tags.
const MARKUP: &[&str] = &["xml", "svg", "vue", "astro", "twig", "xsd", "xsl", "plist"];

/// Quotes that come in pairs, and the letters allowed before them.
fn quotes(lang: Option<Lang>) -> (&'static str, &'static str) {
    match lang {
        // `'a` is a lifetime.
        Some(Lang::Rust) => ("\"", "br"),
        Some(Lang::Python) => ("\"'", "rfbuRFBU"),
        // Prose has apostrophes.
        None | Some(Lang::Markdown) => ("\"`", ""),
        Some(_) => ("\"'`", ""),
    }
}

impl App {
    fn lang_of(&self, doc: DocId) -> Option<Lang> {
        self.docs.get(&doc)?.path().and_then(Lang::from_path)
    }

    /// Tags are closed at char `pos` of `doc`.
    fn tags_at(&self, doc: DocId, pos: usize) -> bool {
        let Some(buf) = self.docs.get(&doc) else {
            return false;
        };
        match self.lang_of(doc) {
            Some(Lang::Html | Lang::Svelte | Lang::JavaScript | Lang::Tsx) => true,
            Some(Lang::Php) => {
                // Only in the markup around the code.
                let before = buf.rope().slice(..pos.min(buf.len_chars())).to_string();
                before.rfind("<?") <= before.rfind("?>")
            }
            Some(_) => false,
            None => {
                let ext = buf.path().and_then(|p| p.extension()?.to_str());
                ext.is_some_and(|e| MARKUP.contains(&e.to_ascii_lowercase().as_str()))
            }
        }
    }

    /// `(in a string, in a comment)` for a cursor at `pos`.
    pub(crate) fn literal_at(&self, doc: DocId, pos: usize) -> (bool, bool) {
        let (Some(buf), Some(s)) = (self.docs.get(&doc), self.syntax.get(&doc)) else {
            return (false, false);
        };
        let Some(before) = pos.checked_sub(1) else {
            return (false, false);
        };
        let kinds = s.syntax.highlights(buf.rope(), before..pos + 1);
        let kind = |i: usize| kinds.get(i).copied().flatten();
        let text = |k| matches!(k, Some(Highlight::String | Highlight::Escape));
        // Right after the closing quote is outside.
        let closed = buf.char_at(before).is_some_and(|c| "\"'`".contains(c)) && !text(kind(1));
        (
            text(kind(0)) && !closed,
            kind(0) == Some(Highlight::Comment),
        )
    }

    /// Only blanks before `pos` on its line.
    fn at_line_start(&self, doc: DocId, pos: usize) -> bool {
        self.docs.get(&doc).is_some_and(|b| {
            let (line, col) = b.char_to_line_col(pos);
            b.line_text(line).chars().take(col).all(char::is_whitespace)
        })
    }

    /// What `key` does beyond the usual in a document, if anything.
    pub(crate) fn pair_key(&mut self, doc: DocId, sel: Selection, key: KeyInput) -> Option<Change> {
        let m = key.chord.mods;
        let enter = key.chord.key == Key::Enter && !m.ctrl && !m.alt;
        let back = key.chord.key == Key::Backspace && !m.ctrl && !m.alt;
        let special = |c: &char| "()[]{}\"'`>/".contains(*c);
        let typed = key.text.filter(special);
        let auto = self.settings().editor.auto_close;
        if !enter && !(auto && (back || typed.is_some())) {
            return None;
        }
        // Several keys may come between two frames.
        self.sync_syntax(doc);
        self.sync_structure(doc);
        if typed.is_some_and(|c| ")]}".contains(c)) && self.at_line_start(doc, sel.head) {
            // It goes where its opener is: that must be the right one.
            self.refresh_structure(doc);
        }
        let lang = self.lang_of(doc);
        let (quotes, prefixes) = quotes(lang);
        let buf = self.docs.get(&doc)?;
        if back {
            return pairs::backspace(buf, sel, quotes);
        }
        let pos = sel.range().start;
        let (string, comment) = self.literal_at(doc, pos);
        let opener = self
            .structure
            .get(&doc)
            .and_then(|s| s.brackets.open_at(pos));
        let indent = opener.map(|b| {
            let line = buf.line_text(buf.char_to_line(b.pos));
            line.chars()
                .take_while(|c| c.is_whitespace())
                .collect::<String>()
        });
        let at = Context {
            quotes,
            prefixes,
            string,
            comment,
            tags: (enter || matches!(typed, Some('>' | '/'))) && self.tags_at(doc, pos),
            colon: matches!(lang, Some(Lang::Python | Lang::Yaml)),
            opener_indent: indent.as_deref(),
        };
        match typed {
            Some(c) => pairs::typed(buf, sel, c, at),
            None => pairs::enter(buf, sel, &self.doc_cfg(doc).indent, at),
        }
    }
}
