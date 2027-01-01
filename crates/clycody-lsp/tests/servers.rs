//! Runs every language server and linter found on `PATH` against a small broken file.
//!
//! `cargo test -p clycody-lsp --test servers -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clycody_lsp::{
    LINTERS, LspCommand, LspEvent, LspManager, Request, RequestKind, ServerConfig,
    add_builtin_linter, default_linter, default_server, server_key,
};

/// Language id, file, text with a mistake, and part of the message expected
/// (empty: the server reports nothing by itself, so it is asked to hover).
const CASES: &[(&str, &str, &str, &str)] = &[
    ("python", "a.py", "x: int = 'a'\n", "assignable"),
    ("typescript", "a.ts", "let x: number = 'a';\n", "assignable"),
    ("javascriptreact", "a.jsx", "const a = ;\n", "xpression"),
    ("json", "a.json", "{ \"a\": }\n", "Value expected"),
    ("shellscript", "a.sh", "#!/bin/sh\necho hi\n", ""),
    (
        "go",
        "a.go",
        "package a\n\nfunc f() int { return \"\" }\n",
        "cannot use",
    ),
    ("c", "a.c", "int f(void) { return x; }\n", "undeclared"),
    ("cpp", "a.cpp", "class A { int x }\n", "Expected"),
    ("php", "a.php", "<?php\nfunction ( {\n", "xpected"),
    ("yaml", "a.yaml", "a: [1\nb: 2\n", "Flow"),
    ("html", "a.html", "<p>x</p>\n", ""),
    ("css", "a.css", "a { color: }\n", "value expected"),
    ("scss", "a.scss", "$a: ;\n", "expected"),
    ("dockerfile", "Dockerfile", "FRO x\n", "FROM"),
    ("svelte", "a.svelte", "<p>{#if}</p>\n", ""),
];

fn on_path(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|d| d.join(program).is_file())
}

fn workspace(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clycody-servers-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("go.mod"), "module a\n\ngo 1.21\n").unwrap();
    dir
}

/// What the server answers about `path`, or why it does not.
fn check(
    root: &Path,
    server: ServerConfig,
    id: &str,
    path: &Path,
    text: &str,
    want: &str,
) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    let emit = move |e| drop(tx.send(e));
    let mut m = LspManager::with_resolver(root, emit, move |_| vec![server.clone()]).unwrap();
    m.send(
        id,
        LspCommand::DidOpen {
            path: path.into(),
            language_id: id.into(),
            version: 1,
            text: text.into(),
        },
    );
    if want.is_empty() {
        let hover = Request {
            id: 1,
            kind: RequestKind::Hover,
            path: path.into(),
            line: 0,
            col: 1,
            line_text: text.lines().next().unwrap_or_default().into(),
        };
        m.send(id, LspCommand::Request(hover));
    }
    let end = Instant::now() + Duration::from_secs(60);
    let mut last = String::from("no answer");
    let result = loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(LspEvent::Diagnostics { diagnostics, .. }) => {
                let text: Vec<String> = diagnostics.into_iter().map(|d| d.message).collect();
                let text = text.join(" | ");
                if !want.is_empty() && text.contains(want) {
                    break Ok(text);
                }
                last = text;
            }
            Ok(LspEvent::Response { result, .. }) => break result.map(|r| format!("{r:?}")),
            Ok(LspEvent::Unavailable { command, .. }) => break Ok(format!("- needs {command}")),
            Ok(LspEvent::Exited { error, .. }) => break Err(format!("exited: {error:?}")),
            Ok(_) => {}
            Err(_) => break Err(last),
        }
    };
    m.shutdown(Duration::from_secs(1));
    result
}

#[test]
#[ignore = "runs the language servers on PATH"]
fn installed_servers_answer() {
    let root = workspace("main");
    let mut failed = Vec::new();
    for (id, file, text, want) in CASES {
        let path = root.join(file);
        std::fs::write(&path, text).unwrap();
        let server = default_server(server_key(id)).unwrap();
        let installed = std::iter::once(&server.command)
            .chain(server.fallbacks.iter().map(|f| &f.command))
            .any(|c| on_path(c));
        if !installed {
            println!("{id:16} -  {} is not installed", server.command);
            continue;
        }
        match check(&root, server, id, &path, text, want) {
            Ok(got) => println!("{id:16} ok {}", got.replace('\n', " ")),
            Err(e) => {
                println!("{id:16} FAILED {e}");
                failed.push(*id);
            }
        }
        // The next server should not see this one's file.
        let _ = std::fs::remove_file(&path);
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failed.is_empty(), "{failed:?}");
}

/// Linter, language id, file, text, part of the message expected, and a
/// configuration file to write.
type LintCase = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<(&'static str, &'static str)>,
);

#[rustfmt::skip]
const LINTS: &[LintCase] = &[
    ("clippy", "rust", "src/main.rs", "fn main() {\n    let v: Vec<u8> = Vec::new();\n    if v.len() == 0 {}\n}\n",
        "is_empty", Some(("Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"))),
    ("staticcheck", "go", "a.go", "package a\n\nfunc F(b bool) bool { return b == true }\n", "omit comparison", None),
    ("ruff", "python", "a.py", "import os\n", "unused", None),
    ("oxlint", "javascript", "a.js", "debugger;\n", "debugger", None),
    ("biome", "javascript", "a.js", "debugger;\n", "debugger", Some(("biome.json", "{}"))),
    ("eslint", "javascript", "a.js", "debugger;\n", "debugger",
        Some(("eslint.config.js", "module.exports = [{ rules: { 'no-debugger': 'error' } }];\n"))),
];

#[test]
#[ignore = "runs the linters on PATH"]
fn installed_linters_report() {
    assert_eq!(LINTS.len(), LINTERS.len());
    let mut failed = Vec::new();
    for (name, id, file, text, want, config) in LINTS {
        let root = workspace(name);
        if let Some((file, text)) = config {
            std::fs::write(root.join(file), text).unwrap();
        }
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let server = default_linter(name).unwrap_or_else(|| {
            let mut main = default_server(id).unwrap();
            add_builtin_linter(&mut main, name);
            main
        });
        // ESLint itself has to be in the project.
        #[cfg(unix)]
        if *name == "eslint" {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let bins = std::env::split_paths(&path).filter(|d| d.join("eslint").is_file());
            if let Some(modules) = bins.filter_map(|d| Some(d.parent()?.to_path_buf())).next() {
                std::os::unix::fs::symlink(modules, root.join("node_modules")).unwrap();
            }
        }
        if !on_path(&server.command) {
            println!("{name:16} -  {} is not installed", server.command);
            continue;
        }
        match check(&root, server, id, &path, text, want) {
            Ok(got) => println!("{name:16} ok {}", got.replace('\n', " ")),
            Err(e) => {
                println!("{name:16} FAILED {e}");
                failed.push(*name);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
    assert!(failed.is_empty(), "{failed:?}");
}
