//! clycody — CLI code IDE.
//!
//! Composition root: parses flags, resolves the workspace, loads the config
//! layers and starts the UI. Workspace trust lands in a later phase (see
//! `docs/cli-lifecycle.md`).

// Not wired yet; keeps the crate graph from the architecture doc.
use clycody_agent as _;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clycody_config::{ConfigSources, Watcher, user_config_path};

const USAGE: &str = "\
clycody — CLI code IDE

Usage:
  clycody [PATH]      Open a folder (default: .) or a file
  cly [PATH]          Same, shorter (installed by scripts/install.sh)

Options:
  --config FILE       Use FILE instead of the user config
  --set KEY=VALUE     Override a setting, e.g. --set editor.tab_size=2 (repeatable)
  -r, --read          Open PATH (a Markdown file) in the rendered reader
  -h, --help          Show this help
  -V, --version       Show the version

Keys: Ctrl+P files · Ctrl+Shift+P/F1 commands · Ctrl+B explorer · Ctrl+\\ split · Ctrl+S save · Ctrl+Q quit";

/// What the arguments asked for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Open(OpenArgs),
}

/// Options for starting the editor.
#[derive(Debug, Default, PartialEq, Eq)]
struct OpenArgs {
    path: Option<PathBuf>,
    config: Option<PathBuf>,
    set: Vec<String>,
    read: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut open = OpenArgs::default();
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("`{a}` needs a value"));
        match a.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--config" => open.config = Some(value()?.into()),
            "--set" => open.set.push(value()?),
            "-r" | "--read" => open.read = true,
            s if s.starts_with('-') && s != "-" => return Err(format!("unknown option `{s}`")),
            s => {
                if open.path.replace(PathBuf::from(s)).is_some() {
                    return Err("expected at most one PATH".into());
                }
            }
        }
    }
    Ok(Command::Open(open))
}

fn config_sources(args: &OpenArgs, root: &Path) -> Result<ConfigSources, String> {
    match &args.config {
        Some(file) => ConfigSources::with_file(file, root, &args.set),
        None => ConfigSources::new(
            user_config_path(|name| std::env::var_os(name)),
            root,
            &args.set,
        ),
    }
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

/// The user's SSH configuration (or `CLYCODY_SSH_CONFIG`), and the saved
/// tunnels next to the config file.
fn ssh_files() -> clycody_tui::tunnels::SshFiles {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let custom = var("CLYCODY_SSH_CONFIG").map(PathBuf::from);
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let own = home.map(|h| PathBuf::from(h).join(".ssh").join("config"));
    clycody_tui::tunnels::SshFiles {
        custom: custom.is_some(),
        config: custom.or(own),
        saved: user_config_path(|name| std::env::var_os(name)).map(|p| p.with_file_name("tunnels")),
    }
}

fn main() -> ExitCode {
    let cmd = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("clycody: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let args = match cmd {
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("clycody {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Open(args) => args,
    };
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        eprintln!("clycody: needs an interactive terminal");
        return ExitCode::from(2);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (root, file) = match resolve(args.path.as_deref().unwrap_or(Path::new(".")), &cwd) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("clycody: {e}");
            return ExitCode::from(1);
        }
    };
    let watcher = match config_sources(&args, &root) {
        Ok(sources) => Watcher::new(sources),
        Err(e) => {
            eprintln!("clycody: {e}");
            return ExitCode::from(2);
        }
    };
    let mut app = clycody_tui::App::new(&root);
    app.configure(watcher.sources().load());
    app.set_config_sources(watcher.sources().clone());
    app.set_ssh_files(ssh_files());
    let config = user_config_path(|name| std::env::var_os(name));
    app.set_databases_file(config.map(|p| p.with_file_name("databases")));
    match (file, args.read) {
        (Some(f), read) => {
            if let Err(e) = app.open_path(&f) {
                eprintln!("clycody: {e}");
                return ExitCode::from(1);
            }
            if read && !app.read_mode() {
                eprintln!("clycody: --read needs a Markdown file");
                return ExitCode::from(2);
            }
        }
        (None, true) => {
            eprintln!("clycody: --read needs a Markdown file");
            return ExitCode::from(2);
        }
        (None, false) => {}
    }
    match clycody_tui::run(app, watcher) {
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
        assert_eq!(args(&[]), Ok(Command::Open(OpenArgs::default())));
        let want = OpenArgs {
            path: Some("src".into()),
            config: Some("c.toml".into()),
            set: vec!["a=1".into(), "b=2".into()],
            read: false,
        };
        assert_eq!(
            args(&["--set", "a=1", "src", "--config", "c.toml", "--set", "b=2"]),
            Ok(Command::Open(want))
        );
        assert!(args(&["--set"]).is_err());
        assert_eq!(args(&["-h"]), Ok(Command::Help));
        assert_eq!(args(&["x", "--version"]), Ok(Command::Version));
        assert!(args(&["--nope"]).is_err());
        assert!(args(&["a", "b"]).is_err());
        let Ok(Command::Open(o)) = args(&["-r", "README.md"]) else {
            panic!("expected open");
        };
        assert!(o.read && o.path.as_deref() == Some(Path::new("README.md")));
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
