//! Starting `git`.

use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// `git` in one folder.
pub(crate) struct Git {
    dir: PathBuf,
}

impl Git {
    pub(crate) fn new(dir: &Path) -> Self {
        Self { dir: dir.into() }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.dir)
            // A repository may name a program here that `status` would run.
            .args(["-c", "core.fsmonitor=false"])
            .args(["-c", "core.quotePath=false"])
            .args(["-c", "diff.submodule=short"])
            // File names are names, never patterns.
            .arg("--literal-pathspecs")
            .args(args)
            // No prompts: the screen belongs to the editor.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("LC_ALL", "C")
            .env_remove("GPG_TTY")
            // Reading must not get in the way of a `git` in a terminal.
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Set when git itself started the editor.
        for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
            c.env_remove(var);
        }
        c
    }

    pub(crate) fn run(&self, args: &[&str], input: Option<&str>) -> Result<Output, String> {
        let mut command = self.command(args);
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|e| match e.kind() {
            ErrorKind::NotFound => "git is not installed".to_string(),
            _ => format!("git: {e}"),
        })?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // Git may stop before reading it; its own error says why.
            let _ = stdin.write_all(text.as_bytes());
        }
        child.wait_with_output().map_err(|e| format!("git: {e}"))
    }

    /// Standard output of a command that must succeed.
    pub(crate) fn output(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let out = self.run(args, input)?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let both = [out.stderr, out.stdout].concat();
        Err(error_line(&String::from_utf8_lossy(&both)))
    }

    /// Runs `args` on `paths`, in batches that fit a command line.
    pub(crate) fn paths(&self, args: &[&str], paths: &[String]) -> Result<(), String> {
        for batch in paths.chunks(200) {
            let all: Vec<&str> = args
                .iter()
                .copied()
                .chain(["--"])
                .chain(batch.iter().map(String::as_str))
                .collect();
            self.output(&all, None)?;
        }
        Ok(())
    }

    /// First `max` bytes of a command's output, whatever its exit code.
    pub(crate) fn capped(&self, args: &[&str], max: usize) -> String {
        let Ok(mut child) = self.command(args).stderr(Stdio::null()).spawn() else {
            return String::new();
        };
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            let _ = out.take(max as u64).read_to_end(&mut bytes);
        }
        let _ = child.kill();
        let _ = child.wait();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// The line of git's output that says what went wrong.
pub(crate) fn error_line(text: &str) -> String {
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
    let marked = lines().find_map(|l| {
        l.strip_prefix("fatal: ")
            .or_else(|| l.strip_prefix("error: "))
    });
    marked
        .or_else(|| lines().next_back())
        .unwrap_or("git failed")
        .to_string()
}
