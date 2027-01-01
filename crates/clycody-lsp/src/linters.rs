//! Built-in table of linters.
//!
//! A linter is a second language server for a file: it only reports
//! problems. Clippy and staticcheck are options of the main server instead.

use serde_json::{Map, Value, json};

use crate::servers::{ServerCommand, ServerConfig};

const JS: &[&str] = &[
    "javascript",
    "javascriptreact",
    "typescript",
    "typescriptreact",
];

/// A linter clycody knows.
#[derive(Debug)]
pub struct LinterInfo {
    /// Name, used in `[lint.<name>]`.
    pub name: &'static str,
    /// Display name.
    pub title: &'static str,
    /// What it does and when it runs.
    pub about: &'static str,
    /// LSP language ids it checks.
    pub languages: &'static [&'static str],
    /// Program and arguments; `None` for an option of the main server.
    pub command: Option<(&'static str, &'static [&'static str])>,
    /// Runs only in projects with one of these files. Empty: always.
    pub markers: &'static [&'static str],
    /// On unless the user says otherwise.
    pub enabled: bool,
}

/// Every built-in linter.
pub static LINTERS: &[LinterInfo] = &[
    LinterInfo {
        name: "clippy",
        title: "Clippy",
        about: "Rust: rust-analyzer checks with cargo clippy instead of cargo check, when it is installed (rustup component add clippy).",
        languages: &["rust"],
        command: None,
        markers: &[],
        enabled: true,
    },
    LinterInfo {
        name: "staticcheck",
        title: "Staticcheck",
        about: "Go: the extra checks that come with gopls.",
        languages: &["go"],
        command: None,
        markers: &[],
        enabled: true,
    },
    LinterInfo {
        name: "ruff",
        title: "Ruff",
        about: "Python linter. To install: pip install ruff, or uv tool install ruff.",
        languages: &["python"],
        command: Some(("ruff", &["server"])),
        markers: &[],
        enabled: true,
    },
    LinterInfo {
        name: "oxlint",
        title: "Oxlint",
        about: "JavaScript and TypeScript linter that needs no configuration. To install: npm install -g oxlint.",
        languages: JS,
        command: Some(("oxlint", &["--lsp"])),
        markers: &[],
        enabled: true,
    },
    LinterInfo {
        name: "biome",
        title: "Biome",
        about: "JavaScript, TypeScript, JSON and CSS linter, in projects with a biome.json. To install: npm install -g @biomejs/biome.",
        languages: &[
            "javascript",
            "javascriptreact",
            "typescript",
            "typescriptreact",
            "json",
            "css",
        ],
        command: Some(("biome", &["lsp-proxy"])),
        markers: &["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"],
        enabled: true,
    },
    LinterInfo {
        name: "eslint",
        title: "ESLint",
        about: "JavaScript and TypeScript linter, in projects with an ESLint configuration. Off by default because it runs code from the project: turn it on if you trust what you open. Needs eslint in the project and its server: npm install -g vscode-langservers-extracted.",
        languages: JS,
        command: Some(("vscode-eslint-language-server", &["--stdio"])),
        markers: &[
            "eslint.config.js",
            "eslint.config.mjs",
            "eslint.config.cjs",
            "eslint.config.ts",
            "eslint.config.mts",
            "eslint.config.cts",
            ".eslintrc",
            ".eslintrc.js",
            ".eslintrc.cjs",
            ".eslintrc.json",
            ".eslintrc.yml",
            ".eslintrc.yaml",
        ],
        enabled: false,
    },
];

/// Linter called `name`.
pub fn linter_info(name: &str) -> Option<&'static LinterInfo> {
    LINTERS.iter().find(|l| l.name == name)
}

/// How to start the built-in linter `name`, if it is a program.
pub fn default_linter(name: &str) -> Option<ServerConfig> {
    let info = linter_info(name)?;
    let (command, args) = info.command?;
    let mut server = ServerConfig::linter(name, command);
    server.args = args.iter().map(|a| (*a).into()).collect();
    server.markers = info.markers.iter().map(|m| (*m).into()).collect();
    Some(server)
}

/// Turns on the linter `name` built into `server`.
pub fn add_builtin_linter(server: &mut ServerConfig, name: &str) {
    match name {
        "clippy" if server.command.ends_with("rust-analyzer") => {
            server.options = json!({ "check": { "command": "clippy" } });
            // Without clippy there would be no compiler errors either.
            server.options_need = Some(ServerCommand {
                command: "cargo".into(),
                args: vec!["clippy".into(), "--version".into()],
            });
        }
        "staticcheck" if server.command.ends_with("gopls") => {
            // Without the style checks staticcheck itself leaves off.
            let style = ["ST1000", "ST1003", "ST1016", "ST1020", "ST1021", "ST1022"];
            let off: Map<String, Value> = style
                .iter()
                .map(|s| (s.to_string(), false.into()))
                .collect();
            server.options = json!({ "staticcheck": true, "analyses": off });
        }
        _ => {}
    }
}

/// What the ESLint server asks for; it fails if any of it is missing.
pub(crate) fn eslint_settings(root_uri: &str) -> Value {
    json!({
        "validate": "on",
        "run": "onType",
        "packageManager": null,
        "useESLintClass": false,
        "experimental": {},
        "codeActionOnSave": { "enable": false, "mode": "all" },
        "codeAction": {
            "disableRuleComment": { "enable": false, "location": "separateLine" },
            "showDocumentation": { "enable": false }
        },
        "format": false,
        "quiet": false,
        "onIgnoredFiles": "off",
        "rulesCustomizations": [],
        "problems": { "shortenToSingleLine": false },
        "nodePath": null,
        "workingDirectory": { "mode": "location" },
        "workspaceFolder": { "uri": root_uri, "name": "workspace" }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{default_server, server_info};

    #[test]
    fn table() {
        for l in LINTERS {
            assert!(server_info(l.name).is_none(), "{} is a language", l.name);
            assert!(l.languages.iter().all(|id| server_info(id).is_some()));
            assert_eq!(default_linter(l.name).is_some(), l.command.is_some());
        }
        assert!(!linter_info("eslint").unwrap().enabled, "runs project code");
        let ruff = default_linter("ruff").unwrap();
        assert!(ruff.linter && !ruff.expected);
        assert_eq!(ruff.args, ["server"]);
    }

    #[test]
    fn built_in_linters_need_their_server() {
        let mut ra = default_server("rust").unwrap();
        add_builtin_linter(&mut ra, "clippy");
        assert_eq!(ra.options["check"]["command"], "clippy");
        let mut other = default_server("rust").unwrap();
        other.command = "other".into();
        add_builtin_linter(&mut other, "clippy");
        assert!(other.options.is_null());
    }
}
