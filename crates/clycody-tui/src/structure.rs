//! What the text says about its own structure: brackets and indentation.

use std::ops::Range;

use clycody_core::bracket::{Bracket, Brackets};
use clycody_core::indent::{self, Guides, Indent};
use clycody_core::{DocId, DocVersion, DocumentBuffer, Selection};

use crate::app::App;
use crate::editor::EditorConfig;

/// Longer texts without a grammar are not searched for brackets.
const MAX_PLAIN: usize = 1 << 20;

/// Structure of one document.
#[derive(Debug)]
pub struct Structure {
    version: DocVersion,
    /// Its brackets.
    pub brackets: Brackets,
    /// They come from a grammar. Without one, `:)` in prose is a bracket
    /// too, so they get no colours.
    pub code: bool,
    indent: Option<Indent>,
}

fn plain_brackets(buf: &DocumentBuffer) -> Brackets {
    if buf.len_chars() > MAX_PLAIN {
        return Brackets::default();
    }
    let chars = buf.rope().chars().enumerate();
    Brackets::pair(chars.filter(|(_, c)| matches!(c, '(' | ')' | '[' | ']' | '{' | '}')))
}

impl App {
    /// Brings the structure of `doc` up to date. Call after it was parsed.
    pub(crate) fn sync_structure(&mut self, doc: DocId) {
        let Some(buf) = self.docs.get(&doc) else {
            return;
        };
        let version = buf.version();
        if self
            .structure
            .get(&doc)
            .is_some_and(|s| s.version == version)
        {
            return;
        }
        let syntax = self.syntax.get(&doc).map(|s| &s.syntax);
        let syntax = syntax.filter(|s| s.is_parsed());
        let brackets = match syntax {
            Some(s) => Brackets::pair(s.brackets(buf.rope())),
            None => plain_brackets(buf),
        };
        let new = Structure {
            version,
            brackets,
            code: syntax.is_some(),
            indent: indent::detect(buf.rope()),
        };
        self.structure.insert(doc, new);
    }

    /// One step of indentation in `doc`: what the file has, else what its
    /// language usually has, else the setting.
    pub(crate) fn indent_of(&self, doc: DocId) -> Indent {
        let e = &self.settings().editor;
        let setting = match e.insert_spaces {
            true => Indent::Spaces(e.tab_size),
            false => Indent::Tab,
        };
        if !e.detect_indent {
            return setting;
        }
        let detected = self.structure.get(&doc).and_then(|s| s.indent);
        let path = self.docs.get(&doc).and_then(|b| b.path());
        let usual = || {
            let lang = path.and_then(clycody_syntax::Lang::from_path)?;
            lang.usual_indent().map(|n| match n {
                0 => Indent::Tab,
                n => Indent::Spaces(n),
            })
        };
        detected.or_else(usual).unwrap_or(setting)
    }

    /// The editor settings as they apply to `doc`.
    pub(crate) fn doc_cfg(&self, doc: DocId) -> EditorConfig {
        let indent = match self.indent_of(doc) {
            Indent::Tab => "\t".into(),
            Indent::Spaces(n) => " ".repeat(n),
        };
        EditorConfig {
            indent,
            ..self.cfg.clone()
        }
    }

    /// Guide lines of `doc`, when they are on.
    pub(crate) fn guides(&self, doc: DocId) -> Option<Guides<'_>> {
        let tab_width = self.cfg.tab_width;
        let step = match self.indent_of(doc) {
            Indent::Tab => tab_width,
            Indent::Spaces(n) => n,
        };
        self.settings().editor.indent_guides.then_some(Guides {
            rope: self.docs.get(&doc)?.rope(),
            step: step.max(1),
            tab_width,
        })
    }

    /// Brackets of `doc` in `chars` that are drawn in colour.
    pub(crate) fn colored_brackets(&self, doc: DocId, chars: Range<usize>) -> &[Bracket] {
        let on = self.settings().editor.bracket_colors;
        let s = self.structure.get(&doc).filter(|s| on && s.code);
        s.map_or(&[], |s| s.brackets.within(chars))
    }

    /// The pair at a cursor: both positions.
    pub(crate) fn bracket_pair(&self, doc: DocId, sel: Selection) -> Option<[usize; 2]> {
        let b = self.structure.get(&doc)?.brackets.beside(sel.head)?;
        let pair = [b.pos, b.partner?];
        sel.is_empty().then_some(pair)
    }

    /// Jumps between the brackets of a pair, or to the start of the
    /// innermost one around the cursor.
    pub(crate) fn match_bracket(&mut self) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        self.sync_structure(doc);
        let head = self.views.get(&tab).map_or(0, |v| v.sel.head);
        let Some(s) = self.structure.get(&doc) else {
            return;
        };
        let to = match s.brackets.beside(head) {
            Some(b) if b.partner.is_none() => return self.info("This bracket has no pair"),
            Some(b) => b.partner,
            None => s.brackets.around(head).map(|b| b.pos),
        };
        match to {
            Some(pos) => self.set_selection(tab, Selection::point(pos)),
            None => self.info("No brackets around the cursor"),
        }
    }
}
