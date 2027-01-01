//! Language registry: detection, grammars and highlight queries.

use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Query};

use crate::Highlight;

macro_rules! languages {
    ($($variant:ident $name:literal $id:literal
        names $names:tt ext $exts:tt files $files:tt;)*) => {
        /// Languages clycody knows. Most have a grammar (each behind a
        /// `lang-*` feature); the others only get a language server.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Lang {
            $(#[doc = $name] $variant,)*
        }

        const TABLE: &[Entry] = &[$(Entry {
            lang: Lang::$variant,
            name: $name,
            id: $id,
            names: &$names,
            exts: &$exts,
            files: &$files,
        }),*];

        impl Lang {
            /// Every language, with a grammar or not.
            pub const ALL: &'static [Lang] = &[$(Lang::$variant),*];
        }
    };
}

struct Entry {
    lang: Lang,
    name: &'static str,
    /// Identifier shared by editors and language servers.
    id: &'static str,
    /// Names on Markdown code fences, besides `id`.
    names: &'static [&'static str],
    /// File extensions, lower case.
    exts: &'static [&'static str],
    /// Whole file names.
    files: &'static [&'static str],
}

languages! {
    Rust "Rust" "rust" names ["rs"] ext ["rs"] files [];
    Python "Python" "python" names ["py", "python3"] ext ["py", "pyi", "pyw"] files [];
    JavaScript "JavaScript" "javascript" names ["js", "jsx", "mjs", "cjs", "node"]
        ext ["js", "mjs", "cjs", "jsx"] files [];
    TypeScript "TypeScript" "typescript" names ["ts"] ext ["ts", "mts", "cts"] files [];
    Tsx "TSX" "typescriptreact" names ["tsx"] ext ["tsx"] files [];
    Json "JSON" "json" names ["jsonc", "json5"] ext ["json", "jsonc"] files [];
    Toml "TOML" "toml" names [] ext ["toml"] files ["Cargo.lock", "Pipfile"];
    Bash "Bash" "shellscript" names ["bash", "sh", "shell", "zsh", "console"]
        ext ["sh", "bash"] files [".bashrc", ".bash_profile", ".profile", "PKGBUILD"];
    Go "Go" "go" names ["golang"] ext ["go"] files [];
    C "C" "c" names ["h"] ext ["c", "h"] files [];
    Cpp "C++" "cpp" names ["c++", "cc", "cxx", "hpp"]
        ext ["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "ipp"] files [];
    Java "Java" "java" names [] ext ["java"] files [];
    CSharp "C#" "csharp" names ["cs", "c#"] ext ["cs", "csx"] files [];
    Php "PHP" "php" names [] ext ["php", "phtml"] files [];
    Ruby "Ruby" "ruby" names ["rb"] ext ["rb", "rake", "gemspec", "ru"]
        files ["Gemfile", "Rakefile", "Vagrantfile", "Podfile"];
    Lua "Lua" "lua" names [] ext ["lua"] files [];
    Zig "Zig" "zig" names [] ext ["zig", "zon"] files [];
    Yaml "YAML" "yaml" names ["yml"] ext ["yaml", "yml"] files [".clang-format", ".clangd"];
    Html "HTML" "html" names ["htm"] ext ["html", "htm", "xhtml"] files [];
    Css "CSS" "css" names [] ext ["css"] files [];
    Scss "SCSS" "scss" names [] ext ["scss"] files [];
    Less "Less" "less" names [] ext ["less"] files [];
    Markdown "Markdown" "markdown" names ["md"] ext ["md", "markdown", "mdown", "mkd"] files [];
    Dockerfile "Dockerfile" "dockerfile" names ["docker"] ext ["dockerfile"]
        files ["Dockerfile", "Containerfile"];
    Sql "SQL" "sql" names ["mysql", "postgresql", "psql", "sqlite"]
        ext ["sql"] files [];
    Svelte "Svelte" "svelte" names [] ext ["svelte"] files [];
}

pub(crate) struct LangConfig {
    pub(crate) language: Language,
    pub(crate) query: Query,
    /// Highlight per capture index.
    pub(crate) kinds: Vec<Option<Highlight>>,
}

impl Lang {
    fn entry(self) -> &'static Entry {
        &TABLE[self as usize]
    }

    fn find(want: impl Fn(&Entry) -> bool) -> Option<Lang> {
        TABLE.iter().find(|e| want(e)).map(|e| e.lang)
    }

    /// Display name.
    pub fn name(self) -> &'static str {
        self.entry().name
    }

    /// Identifier editors and language servers use (`rust`, `shellscript`…).
    pub fn id(self) -> &'static str {
        self.entry().id
    }

    /// Language of a Markdown code fence info string (`rust`, `py`, `sh`…).
    pub fn from_name(name: &str) -> Option<Lang> {
        // The info string may carry attributes: "rust,ignore", "js title=x".
        let name = name
            .split(|c: char| c == ',' || c.is_whitespace() || c == '{')
            .next()?
            .to_ascii_lowercase();
        Self::find(|e| e.id == name || e.names.contains(&name.as_str()))
    }

    /// Columns of a step of indentation where nearly everyone agrees on other
    /// than four spaces; 0 is a tab.
    pub fn usual_indent(self) -> Option<usize> {
        Some(match self {
            Lang::Go => 0,
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Svelte => 2,
            Lang::Json | Lang::Yaml | Lang::Ruby => 2,
            Lang::Html | Lang::Css | Lang::Scss | Lang::Less => 2,
            _ => return None,
        })
    }

    /// Detects the language from a file name / extension.
    pub fn from_path(path: &Path) -> Option<Lang> {
        let name = path.file_name()?.to_str()?;
        if let Some(lang) = Self::find(|e| e.files.contains(&name)) {
            return Some(lang);
        }
        // `Dockerfile.dev`
        if name.starts_with("Dockerfile.") {
            return Some(Lang::Dockerfile);
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::find(|e| e.exts.contains(&ext.as_str()))
    }

    /// Its keywords, as the grammar spells them.
    pub fn keywords(self) -> Vec<&'static str> {
        let Some(config) = self.config() else {
            return Vec::new();
        };
        let l = &config.language;
        // The SQL grammar has a named node for each: `keyword_select`.
        let named = |id| l.node_kind_for_id(id)?.strip_prefix("keyword_");
        if self == Lang::Sql {
            let mut all: Vec<_> = (0..l.node_kind_count() as u16).filter_map(named).collect();
            all.sort_unstable();
            all.dedup();
            return all;
        }
        let word = |k: &&str| k.len() > 1 && k.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        let kinds = (0..l.node_kind_count() as u16).filter(|id| !l.node_kind_is_named(*id));
        let mut all: Vec<_> = kinds.filter_map(|id| l.node_kind_for_id(id)).collect();
        all.retain(|k| word(k) && !k.starts_with('_'));
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Grammar and highlight query; `None` if not compiled in or broken.
    pub(crate) fn config(self) -> Option<&'static LangConfig> {
        static CELLS: [OnceLock<Option<LangConfig>>; TABLE.len()] =
            [const { OnceLock::new() }; TABLE.len()];
        CELLS[self as usize].get_or_init(|| load(self)).as_ref()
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
        #[cfg(feature = "lang-go")]
        Lang::Go => build(
            tree_sitter_go::LANGUAGE.into(),
            tree_sitter_go::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-c")]
        Lang::C => build(
            tree_sitter_c::LANGUAGE.into(),
            tree_sitter_c::HIGHLIGHT_QUERY,
        ),
        // The C++ queries extend the C ones.
        #[cfg(feature = "lang-cpp")]
        Lang::Cpp => build(
            tree_sitter_cpp::LANGUAGE.into(),
            &format!(
                "{}\n{}",
                tree_sitter_cpp::HIGHLIGHT_QUERY,
                tree_sitter_c::HIGHLIGHT_QUERY
            ),
        ),
        #[cfg(feature = "lang-java")]
        Lang::Java => build(
            tree_sitter_java::LANGUAGE.into(),
            tree_sitter_java::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-csharp")]
        Lang::CSharp => build(
            tree_sitter_c_sharp::LANGUAGE.into(),
            tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-php")]
        Lang::Php => build(
            tree_sitter_php::LANGUAGE_PHP.into(),
            tree_sitter_php::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-ruby")]
        Lang::Ruby => build(
            tree_sitter_ruby::LANGUAGE.into(),
            tree_sitter_ruby::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-lua")]
        Lang::Lua => build(
            tree_sitter_lua::LANGUAGE.into(),
            tree_sitter_lua::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-zig")]
        Lang::Zig => build(
            tree_sitter_zig::LANGUAGE.into(),
            tree_sitter_zig::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-yaml")]
        Lang::Yaml => build(
            tree_sitter_yaml::LANGUAGE.into(),
            tree_sitter_yaml::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-html")]
        Lang::Html => build(
            tree_sitter_html::LANGUAGE.into(),
            tree_sitter_html::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-css")]
        Lang::Css => build(
            tree_sitter_css::LANGUAGE.into(),
            tree_sitter_css::HIGHLIGHTS_QUERY,
        ),
        #[cfg(feature = "lang-sql")]
        Lang::Sql => build(
            tree_sitter_sequel::LANGUAGE.into(),
            tree_sitter_sequel::HIGHLIGHTS_QUERY,
        ),
        // No grammar, or not compiled in.
        _ => None,
    }
}
