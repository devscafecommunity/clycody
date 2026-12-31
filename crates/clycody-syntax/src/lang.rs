//! Language registry: detection, grammars and highlight queries.

use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Query};

use crate::Highlight;

/// Languages clycody can highlight (each behind a `lang-*` feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    /// Rust.
    Rust,
    /// Python.
    Python,
    /// JavaScript / JSX.
    JavaScript,
    /// TypeScript.
    TypeScript,
    /// TSX.
    Tsx,
    /// JSON.
    Json,
    /// TOML.
    Toml,
    /// Bash / sh.
    Bash,
}

pub(crate) struct LangConfig {
    pub(crate) language: Language,
    pub(crate) query: Query,
    /// Highlight per capture index.
    pub(crate) kinds: Vec<Option<Highlight>>,
}

impl Lang {
    /// Every language, compiled in or not.
    pub const ALL: &'static [Lang] = &[
        Lang::Rust,
        Lang::Python,
        Lang::JavaScript,
        Lang::TypeScript,
        Lang::Tsx,
        Lang::Json,
        Lang::Toml,
        Lang::Bash,
    ];

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript => "TypeScript",
            Lang::Tsx => "TSX",
            Lang::Json => "JSON",
            Lang::Toml => "TOML",
            Lang::Bash => "Bash",
        }
    }

    /// Language of a Markdown code fence info string (`rust`, `py`, `sh`…).
    pub fn from_name(name: &str) -> Option<Lang> {
        // The info string may carry attributes: "rust,ignore", "js title=x".
        let name = name
            .split(|c: char| c == ',' || c.is_whitespace() || c == '{')
            .next()?
            .to_ascii_lowercase();
        Some(match name.as_str() {
            "rust" | "rs" => Lang::Rust,
            "python" | "py" | "python3" => Lang::Python,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" | "node" => Lang::JavaScript,
            "typescript" | "ts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "json" | "jsonc" | "json5" => Lang::Json,
            "toml" => Lang::Toml,
            "bash" | "sh" | "shell" | "zsh" | "console" | "shellscript" => Lang::Bash,
            _ => return None,
        })
    }

    /// Detects the language from a file name / extension.
    pub fn from_path(path: &Path) -> Option<Lang> {
        let name = path.file_name()?.to_str()?;
        match name {
            "Cargo.lock" | "Pipfile" => return Some(Lang::Toml),
            ".bashrc" | ".bash_profile" | ".profile" | "PKGBUILD" => return Some(Lang::Bash),
            _ => {}
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "rs" => Lang::Rust,
            "py" | "pyi" | "pyw" => Lang::Python,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "json" | "jsonc" => Lang::Json,
            "toml" => Lang::Toml,
            "sh" | "bash" => Lang::Bash,
            _ => return None,
        })
    }

    /// Grammar and highlight query; `None` if not compiled in or broken.
    pub(crate) fn config(self) -> Option<&'static LangConfig> {
        static CELLS: [OnceLock<Option<LangConfig>>; 8] = [const { OnceLock::new() }; 8];
        let idx = Lang::ALL.iter().position(|l| *l == self)?;
        CELLS[idx].get_or_init(|| load(self)).as_ref()
    }

    /// Whether this language's grammar is compiled in and its query loads.
    pub fn is_available(self) -> bool {
        self.config().is_some()
    }
}

fn build(language: Language, query: &str) -> Option<LangConfig> {
    let query = Query::new(&language, query).ok()?;
    let kinds = query
        .capture_names()
        .iter()
        .map(|n| Highlight::from_capture(n))
        .collect();
    Some(LangConfig {
        language,
        query,
        kinds,
    })
}

#[allow(unreachable_code, unused_variables)]
fn load(lang: Lang) -> Option<LangConfig> {
    match lang {
        #[cfg(feature = "lang-rust")]
        Lang::Rust => build(
            tree_sitter_rust::LANGUAGE.into(),
            tree_sitter_rust::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-python")]
        Lang::Python => build(
            tree_sitter_python::LANGUAGE.into(),
            tree_sitter_python::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-javascript")]
        Lang::JavaScript => build(
            tree_sitter_javascript::LANGUAGE.into(),
            &format!(
                "{}\n{}",
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY
            ),
        ),
        // The TypeScript queries extend the JavaScript ones.
        #[cfg(feature = "lang-typescript")]
        Lang::TypeScript => build(
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            &format!(
                "{}\n{}",
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY
            ),
        ),
        #[cfg(feature = "lang-typescript")]
        Lang::Tsx => build(
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            &format!(
                "{}\n{}\n{}",
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY
            ),
        ),
        #[cfg(feature = "lang-json")]
        Lang::Json => build(
            tree_sitter_json::LANGUAGE.into(),
            tree_sitter_json::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-toml")]
        Lang::Toml => build(
            tree_sitter_toml_ng::LANGUAGE.into(),
            tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-bash")]
        Lang::Bash => build(
            tree_sitter_bash::LANGUAGE.into(),
            tree_sitter_bash::HIGHLIGHT_QUERY,
        ),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}
