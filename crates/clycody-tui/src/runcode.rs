//! Running blocks of shell code from Markdown previews, each in a terminal tab
//! of its own.

use clycody_layout::{Direction, TabContent};

use crate::app::App;
use crate::markdown::CodeBlock;
use crate::sessions::SessionKind;

/// Languages that can be run, and the shell for each.
const SHELLS: &[(&[&str], &str)] = &[
    (&["sh"], "sh"),
    (
        &[
            "bash",
            "shell",
            "console",
            "shellsession",
            "shell-session",
            "sh-session",
        ],
        "bash",
    ),
    (&["zsh"], "zsh"),
    (&["fish"], "fish"),
    (&["ksh"], "ksh"),
];

/// What to run for a block of code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Script {
    /// The shell.
    program: &'static str,
    /// The commands.
    text: String,
}

impl Script {
    /// The commands of `code`, if it is for a shell.
    pub(crate) fn of(code: &CodeBlock) -> Option<Self> {
        let lang = code.lang.to_lowercase();
        let (_, program) = SHELLS.iter().find(|(names, _)| names.contains(&&*lang))?;
        let text = commands(&code.code);
        (!text.trim().is_empty()).then_some(Self { program, text })
    }

    fn args(&self) -> Vec<String> {
        // Stop at the first command that fails: the next ones count on it.
        // `fish` has no such option.
        let stop = (self.program != "fish").then_some("-e");
        let args = stop.into_iter().chain(["-c", &self.text]);
        args.map(String::from).collect()
    }

    /// Name for its tab: the first command.
    fn label(&self) -> String {
        let mut lines = self.text.lines().map(str::trim);
        let first = lines.find(|l| !l.is_empty() && !l.starts_with('#'));
        first.unwrap_or(self.program).to_string()
    }
}

/// `code` without prompts and output, if it shows a session: `$ make`.
fn commands(code: &str) -> String {
    let first = code.lines().find(|l| !l.trim().is_empty());
    if !first.is_some_and(|l| l.trim_start().starts_with("$ ")) {
        return code.to_string();
    }
    let mut out: Vec<&str> = Vec::new();
    for line in code.lines() {
        let goes_on = out.last().is_some_and(|l| l.ends_with('\\'));
        match line.trim_start().strip_prefix("$ ") {
            _ if goes_on => out.push(line.strip_prefix("> ").unwrap_or(line)),
            Some(command) => out.push(command),
            None => {}
        }
    }
    out.join("\n")
}

impl App {
    /// Runs `script` in the workspace folder, in the tab it had before if that
    /// is still there.
    pub(crate) fn run_script(&mut self, script: &Script) {
        let run = (Some(script.program.to_string()), script.args());
        let mut all = self.terms.sessions.iter();
        let old = all.find(|s| s.kind == SessionKind::Code && s.run == run);
        let old = old.map(|s| (s.id, s.exited.is_some()));
        if let Some((id, ended)) = old.filter(|(id, _)| self.show_session(Some(*id))) {
            return match self.ws.active_tab().map(|t| t.id).filter(|_| ended) {
                Some(tab) => self.restart_session(tab, id),
                None => self.info("It is still running: Ctrl+T L starts it again"),
            };
        }
        let id = self.spawn(SessionKind::Code, script.label(), run.0, run.1);
        self.open_tool(TabContent::Session(id.0), App::is_shell, Direction::Down);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(lang: &str, code: &str) -> Option<Script> {
        Script::of(&CodeBlock {
            row: 0,
            indent: 0,
            lang: lang.into(),
            code: code.into(),
        })
    }

    #[test]
    fn only_shells_run() {
        for lang in ["sh", "bash", "Bash", "zsh", "shell", "console", "fish"] {
            assert!(script(lang, "ls").is_some(), "{lang}");
        }
        for lang in ["", "php", "sql", "text", "json"] {
            assert!(script(lang, "ls").is_none(), "{lang}");
        }
        assert_eq!(script("sh", "a\nb").unwrap().args(), ["-e", "-c", "a\nb"]);
        assert_eq!(script("fish", "a").unwrap().args(), ["-c", "a"]);
        assert_eq!(
            script("sh", "# note\n\n  make x").unwrap().label(),
            "make x"
        );
    }

    #[test]
    fn sessions_run_without_prompts_and_output() {
        let text = |code| script("console", code).unwrap().text;
        assert_eq!(
            text("$ ls\na.txt\n$ make \\\n>   all\ndone"),
            "ls\nmake \\\n  all"
        );
        assert_eq!(text("echo $ x\n$HOME/run"), "echo $ x\n$HOME/run");
    }
}
