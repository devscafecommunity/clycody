//! clycody — CLI code IDE.
//!
//! Composition root: parses flags, resolves the workspace and starts the UI.
//! Config layering, workspace trust and the async runtime land in later
//! phases (see `docs/cli-lifecycle.md`).

// Not wired yet; keeps the crate graph from the architecture doc.
use clycody_agent as _;
use clycody_lsp as _;
use clycody_syntax as _;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
clycody — CLI code IDE

Usage:
  clycody [PATH]      Open a folder (default: .) or a file

Options:
  -h, --help          Show this help
  -V, --version       Show the version

Keys: Ctrl+P files · Ctrl+Shift+P/F1 commands · Ctrl+B explorer · Ctrl+\\ split · Ctrl+S save · Ctrl+Q quit";

/// What the arguments asked for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Open(PathBuf),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut path = None;
    for a in args {
        match a.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            s if s.starts_with('-') && s != "-" => return Err(format!("unknown option `{s}`")),
            s => {
                if path.replace(PathBuf::from(s)).is_some() {
                    return Err("expected at most one PATH".into());
                }
            }
        }
    }
    Ok(Command::Open(path.unwrap_or_else(|| PathBuf::from("."))))
}

/// Workspace root and optional file to open. A file inside the current
/// directory keeps the current directory as root; otherwise its parent.
fn resolve(path: &Path, cwd: &Path) -> Result<(PathBuf, Option<PathBuf>), String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    if abs.is_dir() {
        let root = abs
            .canonicalize()
            .map_err(|e| format!("{}: {e}", abs.display()))?;
        return Ok((root, None));
    }
    let parent = abs
        .parent()
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("{}: no such directory", abs.display()))?;
    let parent = parent
        .canonicalize()
        .map_err(|e| format!("{}: {e}", parent.display()))?;
    let file = parent.join(
        abs.file_name()
            .ok_or_else(|| format!("{}: not a file path", abs.display()))?,
    );
    let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let root = if file.starts_with(&cwd) { cwd } else { parent };
    Ok((root, Some(file)))
}

fn main() -> ExitCode {
    let cmd = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("clycody: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let path = match cmd {
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("clycody {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Open(p) => p,
    };
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        eprintln!("clycody: needs an interactive terminal");
        return ExitCode::from(2);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (root, file) = match resolve(&path, &cwd) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("clycody: {e}");
            return ExitCode::from(1);
        }
    };
    let mut app = clycody_tui::App::new(&root);
    if let Some(f) = file {
        if let Err(e) = app.open_path(&f) {
            eprintln!("clycody: {e}");
            return ExitCode::from(1);
        }
    }
    match clycody_tui::run(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clycody: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Command, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_arguments() {
        assert_eq!(args(&[]), Ok(Command::Open(".".into())));
        assert_eq!(args(&["src"]), Ok(Command::Open("src".into())));
        assert_eq!(args(&["-h"]), Ok(Command::Help));
        assert_eq!(args(&["x", "--version"]), Ok(Command::Version));
        assert!(args(&["--nope"]).is_err());
        assert!(args(&["a", "b"]).is_err());
    }

    #[test]
    fn resolves_workspace() {
        let d = std::env::temp_dir().join(format!("clycody-cli-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/f.rs"), "").unwrap();
        let canon = d.canonicalize().unwrap();
        assert_eq!(resolve(Path::new("."), &d).unwrap(), (canon.clone(), None));
        let (root, file) = resolve(Path::new("sub/f.rs"), &d).unwrap();
        assert_eq!(root, canon);
        assert_eq!(file.unwrap(), canon.join("sub/f.rs"));
        let (root, _) = resolve(&d.join("sub/new.rs"), Path::new("/")).unwrap();
        assert!(root.ends_with("sub") || root == Path::new("/"));
        assert!(resolve(Path::new("missing/dir/x"), &d).is_err());
    }
}
