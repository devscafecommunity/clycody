//! Built-in table of language servers.

use std::path::Path;

use serde_json::{Value, json};

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    /// Executable.
    pub command: String,
    /// Arguments.
    pub args: Vec<String>,
}

/// How to start a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Executable.
    pub command: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Tried in order when `command` is not installed.
    pub fallbacks: Vec<ServerCommand>,
    /// Say so when nothing is installed.
    pub expected: bool,
}

/// A group of languages served by one process.
#[derive(Debug)]
pub struct ServerInfo {
    /// Group name, used in `[lsp.<key>]`.
    pub key: &'static str,
    /// Display name.
    pub title: &'static str,
    /// LSP language ids it handles.
    languages: &'static [&'static str],
    /// Programs and arguments, preferred first.
    commands: &'static [(&'static str, &'static [&'static str])],
    /// How to install the preferred one.
    pub install: &'static str,
    /// Files of this kind are not usually opened for their server: its
    /// absence is no news.
    optional: bool,
}

const STDIO: &[&str] = &["--stdio"];
const VSCODE: &str = "npm install -g vscode-langservers-extracted";

const fn server(
    key: &'static str,
    title: &'static str,
    languages: &'static [&'static str],
    commands: &'static [(&'static str, &'static [&'static str])],
    install: &'static str,
) -> ServerInfo {
    ServerInfo {
        key,
        title,
        languages,
        commands,
        install,
        optional: false,
    }
}

const fn optional(info: ServerInfo) -> ServerInfo {
    ServerInfo {
        optional: true,
        ..info
    }
}

/// Every server group.
#[rustfmt::skip]
pub static SERVERS: &[ServerInfo] = &[
    server("rust", "Rust", &["rust"], &[("rust-analyzer", &[])],
        "rustup component add rust-analyzer"),
    server("python", "Python", &["python"],
        &[("pyright-langserver", STDIO), ("basedpyright-langserver", STDIO), ("pylsp", &[]), ("jedi-language-server", &[])],
        "npm install -g pyright"),
    server("typescript", "JavaScript / TypeScript",
        &["javascript", "javascriptreact", "typescript", "typescriptreact"],
        // TypeScript 7 is its own server and no longer works with the others.
        &[("typescript-language-server", STDIO), ("vtsls", STDIO), ("tsc", &["--lsp", "--stdio"])],
        "npm install -g typescript-language-server typescript"),
    server("json", "JSON", &["json"],
        &[("vscode-json-language-server", STDIO), ("vscode-json-languageserver", STDIO)], VSCODE),
    server("toml", "TOML", &["toml"], &[("taplo", &["lsp", "stdio"]), ("tombi", &["lsp"])],
        "cargo install taplo-cli --locked --features lsp"),
    server("shellscript", "Shell", &["shellscript"], &[("bash-language-server", &["start"])],
        "npm install -g bash-language-server"),
    server("go", "Go", &["go"], &[("gopls", &[])],
        "go install golang.org/x/tools/gopls@latest"),
    server("c", "C / C++", &["c", "cpp"], &[("clangd", &[])],
        "the clangd or clang package of your system"),
    server("java", "Java", &["java"], &[("jdtls", &[])],
        "the jdtls package of your system"),
    server("csharp", "C#", &["csharp"], &[("csharp-ls", &[])],
        "dotnet tool install -g csharp-ls"),
    server("php", "PHP", &["php"],
        &[("intelephense", STDIO), ("phpactor", &["language-server"])],
        "npm install -g intelephense"),
    server("ruby", "Ruby", &["ruby"], &[("ruby-lsp", &[]), ("solargraph", &["stdio"])],
        "gem install ruby-lsp"),
    server("lua", "Lua", &["lua"], &[("lua-language-server", &[])],
        "the lua-language-server package of your system"),
    server("zig", "Zig", &["zig"], &[("zls", &[])],
        "the zls package of your system"),
    server("yaml", "YAML", &["yaml"], &[("yaml-language-server", STDIO)],
        "npm install -g yaml-language-server"),
    server("html", "HTML", &["html"],
        &[("vscode-html-language-server", STDIO), ("vscode-html-languageserver", STDIO)], VSCODE),
    server("css", "CSS / SCSS / Less", &["css", "scss", "less"],
        &[("vscode-css-language-server", STDIO), ("vscode-css-languageserver", STDIO)], VSCODE),
    optional(server("markdown", "Markdown", &["markdown"], &[("marksman", &["server"])],
        "the marksman package of your system")),
    optional(server("dockerfile", "Dockerfile", &["dockerfile"], &[("docker-langserver", STDIO)],
        "npm install -g dockerfile-language-server-nodejs")),
    server("svelte", "Svelte", &["svelte"], &[("svelteserver", STDIO)],
        "npm install -g svelte-language-server typescript@6"),
];

/// Server group of an LSP language id (or of a group's own key).
pub fn server_info(language_id: &str) -> Option<&'static ServerInfo> {
    SERVERS
        .iter()
        .find(|s| s.key == language_id || s.languages.contains(&language_id))
}

/// Key of the server group for a language id: JS and TS share one server.
pub fn server_key(language_id: &str) -> &str {
    server_info(language_id).map_or(language_id, |s| s.key)
}

/// Built-in server for an LSP language id.
pub fn default_server(language_id: &str) -> Option<ServerConfig> {
    let info = server_info(language_id)?;
    let mut commands = info.commands.iter().map(|(command, args)| ServerCommand {
        command: (*command).into(),
        args: args.iter().map(|a| (*a).into()).collect(),
    });
    let ServerCommand { command, args } = commands.next()?;
    Some(ServerConfig {
        command,
        args,
        fallbacks: commands.collect(),
        expected: !info.optional,
    })
}

/// Whether a server only gives diagnostics when asked. Others that could be
/// asked also send them, and are better at knowing when.
pub(crate) fn needs_pull(command: &str) -> bool {
    Path::new(command).file_stem().is_some_and(|s| s == "tsc")
}

/// Answers to a server's `workspace/configuration`, by section.
pub(crate) fn server_settings(key: &str) -> Value {
    match key {
        // It fails on a missing section.
        "css" => json!({ "css": {}, "scss": {}, "less": {} }),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        assert_eq!(default_server("rust").unwrap().command, "rust-analyzer");
        assert_eq!(default_server("toml").unwrap().args, ["lsp", "stdio"]);
        let python = default_server("python").unwrap();
        assert_eq!(python.fallbacks[0].command, "basedpyright-langserver");
        assert!(default_server("cobol").is_none());
        assert_eq!(server_key("javascriptreact"), "typescript");
        assert_eq!(server_key("cpp"), "c");
        assert_eq!(server_key("cobol"), "cobol");
        assert!(!default_server("markdown").unwrap().expected);
        let mut seen = std::collections::HashSet::new();
        for s in SERVERS {
            assert!(default_server(s.key).is_some_and(|c| !c.command.is_empty()));
            assert!(!s.install.is_empty() && !s.title.is_empty());
            assert_eq!(server_key(s.key), s.key);
            for id in s.languages {
                assert!(seen.insert(id), "{id} is in two groups");
            }
        }
    }
}
