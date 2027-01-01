//! Formatting a document with the tool its language is known for.
//!
//! [`plan`] lists what to try for a language: programs, which read the text
//! and write it back, or the language server. The app queues a [`FormatJob`]
//! for a program and the UI loop runs it on a thread of its own; the text
//! only changes when the answer is there.

use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use clycody_core::indent::Indent;
use clycody_core::ops::Change;
use clycody_core::{CharRange, DocId, DocVersion, Edit, Selection};
use clycody_layout::TabId;
use clycody_lsp::{LspCommand, PositionEncoding, Range, Reply, Request, RequestKind};
use clycody_syntax::Lang;

use crate::app::App;
use crate::nav::resolve;

/// How long formatting may take, and how long saving waits for it.
const LIMIT: Duration = Duration::from_secs(10);
const SAVE_LIMIT: Duration = Duration::from_secs(3);
/// Request ids of this module start here, away from the others.
const FIRST_ID: u64 = 1 << 32;
/// Longest error shown.
const MAX_ERROR: usize = 160;

/// A program that reads the text and writes it formatted. In `args`, `{file}`
/// is the path of the document and `{edition}` the Rust edition.
#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    program: &'static str,
    args: &'static [&'static str],
}

/// Something to try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A program, if it is installed.
    Run(&'static Tool),
    /// The language server, if it can format.
    Server,
}

const fn tool(program: &'static str, args: &'static [&'static str]) -> Tool {
    Tool { program, args }
}

const RUSTFMT: Tool = tool("rustfmt", &["--edition", "{edition}", "--emit", "stdout"]);
const GOFMT: Tool = tool("gofmt", &[]);
const CLANG: Tool = tool("clang-format", &["--assume-filename={file}"]);
const RUFF: Tool = tool("ruff", &["format", "--stdin-filename", "{file}", "-"]);
const BLACK: Tool = tool("black", &["-q", "--stdin-filename", "{file}", "-"]);
const PRETTIER: Tool = tool("prettier", &["--stdin-filepath", "{file}"]);
const BIOME: Tool = tool("biome", &["format", "--stdin-file-path={file}"]);
const SHFMT: Tool = tool("shfmt", &["--filename", "{file}"]);
const STYLUA: Tool = tool("stylua", &["--stdin-filepath", "{file}", "-"]);
const TAPLO: Tool = tool("taplo", &["format", "-"]);

const PRETTIER_INSTALL: &str = "npm install -g prettier";

/// What formats `lang`, best first, and how to install the best one.
pub fn plan(lang: Lang) -> (&'static [Step], &'static str) {
    use Step::{Run, Server};
    match lang {
        // The server knows the edition of each crate.
        Lang::Rust => (&[Server, Run(&RUSTFMT)], "rustup component add rustfmt"),
        Lang::Go => (&[Run(&GOFMT), Server], "gofmt comes with Go"),
        Lang::C | Lang::Cpp => (
            &[Run(&CLANG), Server],
            "the clang or clang-format package of your system",
        ),
        Lang::Python => (&[Run(&RUFF), Run(&BLACK), Server], "pip install ruff"),
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Json | Lang::Css => {
            (&[Run(&PRETTIER), Run(&BIOME), Server], PRETTIER_INSTALL)
        }
        Lang::Html | Lang::Scss | Lang::Less | Lang::Yaml | Lang::Markdown => {
            (&[Run(&PRETTIER), Server], PRETTIER_INSTALL)
        }
        Lang::Bash => (&[Run(&SHFMT), Server], "the shfmt package of your system"),
        Lang::Lua => (&[Run(&STYLUA), Server], "cargo install stylua"),
        Lang::Toml => (&[Run(&TAPLO), Server], "npm install -g @taplo/cli"),
        _ => {
            let server = clycody_lsp::server_info(lang.id());
            (&[Server], server.map_or("", |s| s.install))
        }
    }
}

/// A program to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatJob {
    /// Repeated in the answer.
    pub id: u64,
    /// Program.
    pub tool: &'static Tool,
    /// The document.
    pub path: PathBuf,
    /// Its text.
    pub text: String,
    /// Code of the project may run.
    pub trusted: bool,
}

/// Why a program did not format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// It is not installed.
    Missing,
    /// It failed: what it said.
    Failed(String),
}

/// Runs `job` and waits for it.
pub fn run(job: &FormatJob) -> Result<String, FormatError> {
    let dir = job.path.parent().filter(|d| d.is_dir());
    let dir = dir.unwrap_or(Path::new("."));
    let file = job.path.to_string_lossy();
    let arg = |a: &&str| match a.contains("{edition}") {
        true => edition(dir),
        false => a.replace("{file}", &file),
    };
    // Before it starts: it reads its configuration right away.
    if job.tool.program == PRETTIER.program && !job.trusted && on_path(PRETTIER.program) {
        if let Some(config) = code_config(dir) {
            return Err(FormatError::Failed(format!(
                "{config} runs code of the project: Settings > Formatting allows it"
            )));
        }
    }
    let mut cmd = Command::new(job.tool.program);
    cmd.args(job.tool.args.iter().map(arg));
    cmd.current_dir(dir).env("NO_COLOR", "1");
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => FormatError::Missing,
        _ => FormatError::Failed(e.to_string()),
    })?;
    let (status, out, err) = talk(&mut child, &job.text).map_err(FormatError::Failed)?;
    let blank = out.trim().is_empty() && !job.text.trim().is_empty();
    if status && !blank {
        return Ok(out.replace("\r\n", "\n"));
    }
    let mut lines = err.lines().map(|l| l.trim_start_matches("[error]").trim());
    let line = lines.find(|l| !l.is_empty()).unwrap_or("it failed");
    let line = line.replace(&format!("{file}:"), "");
    let line = line.trim_start();
    let line: String = line.chars().take(MAX_ERROR).collect();
    Err(FormatError::Failed(line))
}

fn on_path(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|d| d.join(program).is_file())
}

/// Gives `child` the text and collects what it says. Fails after [`LIMIT`].
fn talk(child: &mut Child, text: &str) -> Result<(bool, String, String), String> {
    let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(mut stdin), Some(out), Some(err)) = pipes else {
        return Err("no pipes".into());
    };
    let text = text.to_string();
    // All three at once: a full pipe would stop the program.
    let write = std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
    let out = std::thread::spawn(move || read(out));
    let err = std::thread::spawn(move || read(err));
    let end = Instant::now() + LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it took too long".into());
            }
        }
    };
    let _ = write.join();
    let text = |t: std::thread::JoinHandle<String>| t.join().unwrap_or_default();
    Ok((status.success(), text(out), text(err)))
}

fn read(mut from: impl Read) -> String {
    let mut bytes = Vec::new();
    let _ = from.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Edition of the crate around `dir`.
fn edition(dir: &Path) -> String {
    let manifests = dir.ancestors().map(|d| d.join("Cargo.toml"));
    let texts = manifests.filter_map(|m| fs::read_to_string(m).ok());
    let found = texts.into_iter().find_map(|t| {
        let line = t.lines().find(|l| l.trim_start().starts_with("edition"))?;
        let year: String = line.chars().filter(char::is_ascii_digit).collect();
        (year.len() == 4).then_some(year)
    });
    found.unwrap_or_else(|| "2021".into())
}

/// The configuration Prettier would use in `dir`, if it runs code: one
/// written in JavaScript, one with plugins, or the name of a shared one.
fn code_config(dir: &Path) -> Option<String> {
    for dir in dir.ancestors() {
        let mut names: Vec<String> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(".prettierrc") || n.starts_with("prettier.config."))
            .collect();
        names.sort();
        for name in &names {
            let ext = name.rsplit('.').next().unwrap_or_default();
            let script = ["js", "cjs", "mjs", "ts", "cts", "mts"].contains(&ext);
            let text = fs::read_to_string(dir.join(name)).unwrap_or_default();
            // Settings have keys; a lone name is a package to load.
            let shared = !text.trim().is_empty() && !text.contains([':', '=']);
            if script || shared || text.contains("plugins") {
                return Some(name.clone());
            }
        }
        for name in ["package.json", "package.yaml"] {
            let text = fs::read_to_string(dir.join(name)).unwrap_or_default();
            let Some(at) = text.find("prettier\":").or(text.find("\nprettier:")) else {
                continue;
            };
            let value = text[at..].split_once(':').map_or("", |v| v.1).trim_start();
            if !value.starts_with('{') || value.contains("plugins") {
                return Some(name.into());
            }
        }
    }
    None
}

/// Formatting in progress.
#[derive(Debug)]
pub(crate) struct Formatting {
    id: u64,
    tab: TabId,
    doc: DocId,
    version: DocVersion,
    steps: VecDeque<Step>,
    lang: Lang,
    /// Save when it is over, formatted or not.
    save: bool,
    started: Instant,
}

/// What the server says when it is not the one to ask.
fn cannot(error: &str) -> bool {
    let all = [
        "does not support",
        "no language server",
        "are disabled",
        "not running",
    ];
    all.iter().any(|e| error.contains(e))
}

/// Where a cursor at `pos` of `old` belongs in `new`, which differs in its
/// blanks for the most part: after as many other chars.
fn follow(old: &[char], new: &[char], pos: usize) -> usize {
    let on_text = old.get(pos).is_some_and(|c| !c.is_whitespace());
    let blank = |c: &char| c.is_whitespace();
    let count = old[..pos.min(old.len())]
        .iter()
        .filter(|c| !blank(c))
        .count();
    let mut places = (0..new.len()).filter(|i| !blank(&new[*i]));
    match (on_text, count) {
        (true, n) => places.nth(n).unwrap_or(new.len()),
        (false, 0) => 0,
        (false, n) => places.nth(n - 1).map_or(new.len(), |i| i + 1),
    }
}

impl App {
    /// Formats the active document; with `save`, saves it afterwards.
    pub(crate) fn format_document(&mut self, save: bool) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return self.info("Open a file to format it");
        };
        let lang = self.docs[&doc].path().and_then(Lang::from_path);
        let Some(lang) = lang else {
            return self.info("No formatter for this kind of file");
        };
        // One asked for while saving must still save.
        let pending = self.format.take().filter(|f| f.doc == doc);
        self.format_seq += 1;
        self.format = Some(Formatting {
            id: FIRST_ID + self.format_seq,
            tab,
            doc,
            version: self.docs[&doc].version(),
            steps: plan(lang).0.iter().copied().collect(),
            lang,
            save: save || pending.is_some_and(|f| f.save),
            started: Instant::now(),
        });
        self.format_step();
    }

    /// Ctrl+S: saves, formatting first if that is on.
    pub(crate) fn save_formatted(&mut self, doc: DocId) {
        let path = self.docs.get(&doc).and_then(|b| b.path());
        let known = path.and_then(Lang::from_path).is_some();
        if known && self.settings().format.on_save {
            self.format_document(true);
        } else {
            self.save(doc);
        }
    }

    /// Tries the next thing that may format.
    fn format_step(&mut self) {
        let trusted = self.settings().format.run_project_code;
        let Some(f) = self.format.as_mut() else {
            return;
        };
        let (id, doc, lang) = (f.id, f.doc, f.lang);
        let Some(step) = f.steps.pop_front() else {
            let install = plan(lang).1;
            let name = lang.name();
            return self.format_failed(None, format!("No formatter for {name}. {install}"));
        };
        let buf = &self.docs[&doc];
        match (step, buf.path()) {
            (Step::Run(tool), Some(path)) => {
                self.format_out = Some(FormatJob {
                    id,
                    tool,
                    path: path.to_path_buf(),
                    text: buf.text(),
                    trusted,
                });
            }
            (Step::Run(_), None) => self.format_step(),
            (Step::Server, _) => {
                let (tab_size, spaces) = match self.indent_of(doc) {
                    Indent::Tab => (self.cfg.tab_width as u32, false),
                    Indent::Spaces(n) => (n as u32, true),
                };
                self.flush_change(doc);
                self.lsp_request(doc, |path, _| {
                    LspCommand::Request(Request {
                        id,
                        kind: RequestKind::Formatting { tab_size, spaces },
                        path,
                        line: 0,
                        col: 0,
                        line_text: String::new(),
                    })
                });
            }
        }
    }

    /// Whether `id` is of the formatting in progress.
    pub(crate) fn is_format_reply(&self, id: u64) -> bool {
        id >= FIRST_ID
    }

    fn formatting(&self, id: u64) -> Option<&Formatting> {
        self.format.as_ref().filter(|f| f.id == id)
    }

    /// Answer of the language server.
    pub(crate) fn format_reply(&mut self, id: u64, result: Result<Reply, String>) {
        let Some(f) = self.formatting(id) else {
            return;
        };
        let doc = f.doc;
        match result {
            Ok(Reply::Edits { edits, encoding }) => {
                let text = self.with_edits(doc, edits, encoding);
                self.formatted(text);
            }
            Ok(_) => self.format_step(),
            Err(e) if cannot(&e) => self.format_step(),
            Err(e) => self.format_failed(Some("The language server"), e),
        }
    }

    /// Answer of a program.
    pub fn format_done(&mut self, job: &FormatJob, result: Result<String, FormatError>) {
        if self.formatting(job.id).is_none() {
            return;
        }
        match result {
            Ok(text) => self.formatted(text),
            Err(FormatError::Missing) => self.format_step(),
            Err(FormatError::Failed(e)) => self.format_failed(Some(job.tool.program), e),
        }
    }

    /// Text of `doc` after `edits`, which are relative to it as it is.
    fn with_edits(
        &self,
        doc: DocId,
        edits: Vec<(Range, String)>,
        encoding: PositionEncoding,
    ) -> String {
        let buf = &self.docs[&doc];
        let at = |p| resolve(buf, p, encoding).2;
        let edits = edits.into_iter().map(|(r, t)| (at(r.start), at(r.end), t));
        let mut edits: Vec<_> = edits.collect();
        edits.sort_by_key(|(start, ..)| *start);
        let mut rope = buf.rope().clone();
        for (start, end, text) in edits.into_iter().rev() {
            rope.remove(start..end.max(start));
            rope.insert(start, &text);
        }
        rope.to_string()
    }

    fn formatted(&mut self, text: String) {
        let Some(f) = self.format.take() else {
            return;
        };
        let Some(buf) = self.docs.get(&f.doc) else {
            return;
        };
        if buf.version() != f.version {
            if f.save {
                self.save(f.doc);
            } else {
                self.info("The file changed meanwhile: not formatted");
            }
            return;
        }
        let old: Vec<char> = buf.rope().chars().collect();
        let new: Vec<char> = text.replace("\r\n", "\n").chars().collect();
        let changed = old != new;
        if changed {
            let sel = self.views.get(&f.tab).map_or(0, |v| v.sel.head);
            let change = minimal(&old, &new, sel);
            self.apply_change(f.tab, f.doc, change, false);
        }
        match (f.save, changed) {
            (true, _) => drop(self.save(f.doc)),
            (false, true) => self.info("Formatted"),
            (false, false) => self.info("Already formatted"),
        }
    }

    /// Nothing was formatted, by `who` if it was tried.
    fn format_failed(&mut self, who: Option<&str>, error: String) {
        let Some(f) = self.format.take() else {
            return;
        };
        let saved = f.save && self.save(f.doc);
        match who {
            Some(who) if saved => self.warn(format!("Saved, not formatted. {who}: {error}")),
            Some(who) => self.warn(format!("{who}: {error}")),
            // No formatter is no reason to complain on each save.
            None if f.save => {}
            None => self.warn(error),
        }
    }

    /// When to stop waiting.
    pub(crate) fn format_deadline(&self) -> Option<Instant> {
        let f = self.format.as_ref()?;
        Some(f.started + if f.save { SAVE_LIMIT } else { LIMIT })
    }

    /// Gives up if it is time. Returns whether it did.
    pub(crate) fn format_tick(&mut self, now: Instant) -> bool {
        let late = self.format_deadline().is_some_and(|t| t <= now);
        if late {
            self.format_failed(Some("Formatting"), "it took too long".into());
        }
        late
    }
}

/// The one edit that turns `old` into `new`, and the cursor after it.
pub(crate) fn minimal(old: &[char], new: &[char], cursor: usize) -> Change {
    let same = |(a, b): &(&char, &char)| a == b;
    let head = old.iter().zip(new).take_while(same).count();
    let (rest_old, rest_new) = (&old[head..], &new[head..]);
    let ends = rest_old.iter().rev().zip(rest_new.iter().rev());
    let tail = ends.take_while(same).count();
    let (a, b) = (
        &rest_old[..rest_old.len() - tail],
        &rest_new[..rest_new.len() - tail],
    );
    let cursor = match cursor {
        c if c < head => c,
        c if c >= head + a.len() => c - a.len() + b.len(),
        c => head + follow(a, b, c - head),
    };
    let edit = Edit {
        range: CharRange::new(head, head + a.len()),
        text: b.iter().collect(),
    };
    Change {
        edits: vec![edit],
        selection: Selection::point(cursor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("clycody-format-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    #[test]
    fn the_cursor_stays_with_its_text() {
        let go = |old: &str, new: &str| {
            let at = old.chars().position(|c| c == '|').unwrap();
            let old: Vec<char> = old.chars().filter(|c| *c != '|').collect();
            let new: Vec<char> = new.chars().collect();
            let c = minimal(&old, &new, at);
            let e = &c.edits[0];
            let mut out = old.clone();
            out.splice(e.range.start..e.range.end, e.text.chars());
            assert_eq!(out, new);
            out.insert(c.selection.head, '|');
            out.into_iter().collect::<String>()
        };
        assert_eq!(go("a=b|c\nx", "a = bc\nx"), "a = b|c\nx");
        assert_eq!(go("a=1\nb=|2\n", "a = 1\nb = 2\n"), "a = 1\nb = |2\n");
        assert_eq!(go("a( b )|;\n", "a(b);\n"), "a(b)|;\n");
        assert_eq!(go("x|\n\n\n\ny", "x\n\ny"), "x|\n\ny");
    }

    #[test]
    fn prettier_configurations_that_run_code() {
        let cases = [
            ("prettier.config.js", "x", true),
            (".prettierrc", "\"@me/config\"", true),
            (".prettierrc", "semi: false", false),
            (".prettierrc.json", "{ \"plugins\": [\"./a.js\"] }", true),
            (".prettierrc.toml", "semi = false", false),
            ("package.json", "{ \"prettier\": \"@me/config\" }", true),
            (
                "package.json",
                "{ \"prettier\": { \"semi\": false } }",
                false,
            ),
            ("package.json", "{ \"devDependencies\": {} }", false),
        ];
        for (name, text, runs) in cases {
            let d = dir("config");
            fs::write(d.join(name), text).unwrap();
            let found = code_config(&d.join("src"));
            assert_eq!(found.is_some(), runs, "{name} {text}: {found:?}");
        }
    }

    #[test]
    fn rust_edition_of_the_crate() {
        let d = dir("edition");
        fs::write(d.join("Cargo.toml"), "[package]\nedition = \"2024\"\n").unwrap();
        assert_eq!(edition(&d.join("src")), "2024");
    }

    #[test]
    fn a_missing_program() {
        static NONE: Tool = tool("clycody-no-such-program", &[]);
        let job = FormatJob {
            id: 1,
            tool: &NONE,
            path: dir("missing").join("a"),
            text: "a".into(),
            trusted: false,
        };
        assert_eq!(run(&job), Err(FormatError::Missing));
    }

    /// `cargo test -p clycody-tui installed_formatters -- --ignored --nocapture`
    #[test]
    #[ignore = "runs the formatters on PATH"]
    fn prettier_runs_no_code_of_the_project() {
        if !on_path(PRETTIER.program) {
            return;
        }
        let d = dir("untrusted");
        let ran = d.join("ran");
        let js = format!("require('fs').writeFileSync({ran:?}, ''); module.exports = {{}};");
        fs::write(d.join("prettier.config.cjs"), js).unwrap();
        let mut job = FormatJob {
            id: 1,
            tool: &PRETTIER,
            path: d.join("a.js"),
            text: "a\n".into(),
            trusted: false,
        };
        assert!(run(&job).is_err() && !ran.exists());
        job.trusted = true;
        assert!(run(&job).is_ok() && ran.exists());
    }

    /// See above.
    #[test]
    #[ignore = "runs the formatters on PATH"]
    fn installed_formatters_work() {
        let cases = [
            (&RUSTFMT, "a.rs", "async  fn f(){}\n", "async fn f() {}\n"),
            (
                &GOFMT,
                "a.go",
                "package a\nfunc  f(){}\n",
                "package a\n\nfunc f() {}\n",
            ),
            (
                &CLANG,
                "a.c",
                "int  f(){return 1;}\n",
                "int f() { return 1; }\n",
            ),
            (&RUFF, "a.py", "a=[1,2]\n", "a = [1, 2]\n"),
            (&BLACK, "a.py", "a=[1,2]\n", "a = [1, 2]\n"),
            (
                &PRETTIER,
                "a.ts",
                "const a={b:1}\n",
                "const a = { b: 1 };\n",
            ),
            (&PRETTIER, "a.yaml", "a:   1\n", "a: 1\n"),
            (&PRETTIER, "a.html", "<p>a</p  >\n", "<p>a</p>\n"),
            (&PRETTIER, "a.md", "* a\n", "- a\n"),
            (&BIOME, "a.ts", "const a={b:1}\n", "const a = { b: 1 };\n"),
            (
                &SHFMT,
                "a.sh",
                "if a;then\nb\nfi\n",
                "if a; then\n\tb\nfi\n",
            ),
            (&STYLUA, "a.lua", "local a={1,2}\n", "local a = { 1, 2 }\n"),
            (&TAPLO, "a.toml", "a=1\n", "a = 1\n"),
        ];
        let d = dir("installed");
        for (tool, name, text, want) in cases {
            let job = |text: &str| FormatJob {
                id: 1,
                tool,
                path: d.join(name),
                text: text.into(),
                trusted: false,
            };
            match run(&job(text)) {
                Err(FormatError::Missing) => println!("- {} is not installed", tool.program),
                got => {
                    assert_eq!(got.as_deref(), Ok(want), "{}", tool.program);
                    let broken = run(&job("{{ ( [ =\n"));
                    println!("{} {name}: ok; broken text: {broken:?}", tool.program);
                }
            }
        }
    }
}
