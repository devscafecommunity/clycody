//! Suggestions without a language server: words of the open files and the
//! keywords of the language.

use std::collections::HashMap;

use clycody_core::{DocId, DocumentBuffer};
use clycody_lsp::CompletionItem;
use clycody_syntax::Lang;

use crate::app::App;

/// Letters typed before the list opens by itself.
pub(crate) const MIN_TYPED: usize = 2;
/// Shorter words are quicker to type than to pick.
const MIN_WORD: usize = 3;
/// Chars read of each file.
const MAX_CHARS: usize = 500_000;
/// LSP kinds.
const TEXT: u8 = 1;
const KEYWORD: u8 = 14;

/// Words of `buf` and the lines between each and `line`, without the one
/// that starts at `skip`.
fn words(buf: &DocumentBuffer, line: usize, skip: Option<usize>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    let (mut at, mut word, mut start) = (0usize, String::new(), 0);
    let chars = buf.rope().chars().take(MAX_CHARS).chain(['\n']);
    for (i, c) in chars.enumerate() {
        if c.is_alphanumeric() || c == '_' {
            if word.is_empty() {
                start = i;
            }
            word.push(c);
            continue;
        }
        let number = word.starts_with(|c: char| c.is_ascii_digit());
        if word.len() >= MIN_WORD && !number && skip != Some(start) {
            let far = at.abs_diff(line);
            let near = out.entry(std::mem::take(&mut word)).or_insert(far);
            *near = far.min(*near);
        }
        word.clear();
        at += usize::from(c == '\n');
    }
    out
}

impl App {
    /// The list may open by itself in `doc`: it is code, not prose.
    pub(crate) fn words_while_typing(&self, doc: DocId, pos: usize) -> bool {
        let Some(s) = self.syntax.get(&doc) else {
            return false;
        };
        let (string, comment) = self.literal_at(doc, pos);
        s.syntax.lang().is_available() && !string && !comment
    }

    /// Suggestions for the word that starts at `start` in `doc`: what is
    /// closest to the cursor first, then other files and keywords.
    pub(crate) fn word_items(&self, doc: DocId, start: usize) -> Vec<CompletionItem> {
        let mut found: HashMap<String, (usize, u8)> = HashMap::new();
        for (id, buf) in &self.docs {
            let here = *id == doc;
            let line = if here { buf.char_to_line(start) } else { 0 };
            for (word, far) in words(buf, line, here.then_some(start)) {
                let rank = if here { far } else { usize::MAX };
                let old = found.entry(word).or_insert((rank, TEXT));
                old.0 = old.0.min(rank);
            }
        }
        let lang = self.lang(doc);
        // SQL is written in either case: as the word was started.
        let first = self.docs.get(&doc).and_then(|b| b.char_at(start));
        let upper = lang == Some(Lang::Sql) && first.is_some_and(char::is_uppercase);
        for k in lang.map(Lang::keywords).unwrap_or_default() {
            let k = if upper { k.to_uppercase() } else { k.into() };
            found.entry(k).or_insert((usize::MAX, 0)).1 = KEYWORD;
        }
        if self.db.sql_doc() == Some(doc) {
            for (name, kind) in self.db.names() {
                found.insert(name, (0, kind));
            }
        }
        let item = |(word, (rank, kind)): (String, (usize, u8))| CompletionItem {
            kind,
            preselect: !matches!(kind, TEXT | KEYWORD),
            filter_text: word.clone(),
            sort_text: format!("{rank:020}"),
            insert_text: word.clone(),
            label: word,
            ..Default::default()
        };
        found.into_iter().map(item).collect()
    }
}
