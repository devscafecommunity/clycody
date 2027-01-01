//! Owns the tokio runtime and one server process per language.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use crate::client::{self, ClientMsg, Emit, Inbox, Target};
use crate::{LspCommand, LspEvent, ServerCommand, ServerConfig, default_server, server_key};

/// Maps a language id to the server that handles it.
pub type Resolver = Box<dyn Fn(&str) -> Option<ServerConfig> + Send>;

/// Stderr lines kept to explain a failed start.
const STDERR_TAIL: usize = 5;

enum Slot {
    Running(mpsc::Sender<ClientMsg>, tokio::task::JoinHandle<()>),
    Unavailable,
}

/// Commands still to try.
type Commands = std::vec::IntoIter<ServerCommand>;

/// Starts the next command that is installed.
fn spawn_next(commands: &mut Commands, root: &Path) -> Option<(String, io::Result<Child>)> {
    commands.find_map(|server| {
        let mut cmd = Command::new(&server.command);
        cmd.args(&server.args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        match cmd.spawn() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            result => Some((server.command, result)),
        }
    })
}

/// Talks to `child` until it ends. Fails if it never got ready.
async fn session(
    mut child: Child,
    target: &Target,
    inbox: &mut Inbox,
    emit: &Emit,
) -> Result<(), String> {
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipes".into());
    };
    // Drain stderr continuously (a full pipe would block the server) and
    // keep the tail to explain early exits.
    let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                if t.len() == STDERR_TAIL {
                    t.pop_front();
                }
                t.push_back(line);
            }
        });
    }
    let stdout = BufReader::new(stdout);
    let ended = client::run(stdout, stdin, target, inbox, emit.clone()).await;
    // Give the server a moment to exit on its own, then make sure it is gone.
    if tokio::time::timeout(Duration::from_millis(500), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    let Err(reason) = ended else { return Ok(()) };
    if !reason.is_empty() {
        return Err(reason);
    }
    // Let the stderr reader catch the last lines.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let tail = tail.lock().unwrap_or_else(|e| e.into_inner());
    let lines = tail.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
    let text = lines.collect::<Vec<_>>().join(" | ");
    Err(if text.is_empty() {
        "exited during startup".to_string()
    } else {
        text
    })
}

/// Starts servers lazily and routes commands to them.
pub struct LspManager {
    rt: Runtime,
    root: PathBuf,
    emit: Emit,
    servers: HashMap<String, Slot>,
    resolve: Resolver,
}

impl LspManager {
    /// Manager for `root` using the built-in server table.
    pub fn new(
        root: impl Into<PathBuf>,
        emit: impl Fn(LspEvent) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::with_resolver(root, emit, default_server)
    }

    /// Manager with a custom language-id → server table.
    pub fn with_resolver(
        root: impl Into<PathBuf>,
        emit: impl Fn(LspEvent) + Send + Sync + 'static,
        resolve: impl Fn(&str) -> Option<ServerConfig> + Send + 'static,
    ) -> io::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("clycody-lsp")
            .enable_all()
            .build()?;
        Ok(Self {
            rt,
            root: root.into(),
            emit: Arc::new(emit),
            servers: HashMap::new(),
            resolve: Box::new(resolve),
        })
    }

    /// Sends `cmd` to the server for `language_id`, starting it on first use.
    /// Languages without a server (or whose binary is missing) are ignored.
    pub fn send(&mut self, language_id: &str, cmd: LspCommand) {
        let key = server_key(language_id).to_string();
        if !self.servers.contains_key(&key) {
            let slot = self.start(&key, language_id);
            self.servers.insert(key.clone(), slot);
        }
        let request = match &cmd {
            LspCommand::Request(r) => Some(r.id),
            _ => None,
        };
        let problem = match self.servers.get(&key) {
            Some(Slot::Running(tx, _)) => match tx.try_send(ClientMsg::Command(cmd)) {
                Ok(()) => return,
                Err(TrySendError::Full(_)) => "language server is not keeping up",
                Err(TrySendError::Closed(_)) => "language server is not running",
            },
            _ => "no language server is running for this file",
        };
        match request {
            Some(id) => (self.emit)(LspEvent::Response {
                id,
                result: Err(problem.into()),
            }),
            // Without a server, document updates have nowhere to go.
            None if matches!(self.servers.get(&key), Some(Slot::Unavailable)) => {}
            None => (self.emit)(LspEvent::Status {
                language_id: key,
                message: problem.into(),
            }),
        }
    }

    fn start(&self, key: &str, language_id: &str) -> Slot {
        let Some(cfg) = (self.resolve)(language_id) else {
            return Slot::Unavailable;
        };
        let _guard = self.rt.enter();
        let first = ServerCommand {
            command: cfg.command.clone(),
            args: cfg.args,
        };
        let mut commands: Commands = [vec![first], cfg.fallbacks].concat().into_iter();
        let (command, child) = match spawn_next(&mut commands, &self.root) {
            Some((command, Ok(child))) => (command, child),
            other => {
                let (command, error) = match other {
                    Some((command, Err(e))) => (command, e.to_string()),
                    _ => (cfg.command, "not found".into()),
                };
                if cfg.expected {
                    (self.emit)(LspEvent::Unavailable {
                        language_id: key.into(),
                        command,
                        error,
                    });
                }
                return Slot::Unavailable;
            }
        };
        let (preferred, expected) = (cfg.command, cfg.expected);
        let stand_in = command != preferred;
        let (tx, rx) = mpsc::channel(256);
        let emit = self.emit.clone();
        let mut target = Target {
            root: self.root.clone(),
            id: key.to_string(),
            name: command,
        };
        let task = self.rt.spawn(async move {
            let mut inbox = Inbox::from(rx);
            let mut running = Some(child);
            let mut error = None;
            // One that is installed but does not start gives way to the next.
            while let Some(child) = running.take() {
                match session(child, &target, &mut inbox, &emit).await {
                    Ok(()) => error = None,
                    Err(e) => {
                        error.get_or_insert(e);
                        let next = spawn_next(&mut commands, &target.root);
                        if let Some((command, Ok(child))) = next {
                            target.name = command;
                            running = Some(child);
                        }
                    }
                }
            }
            // Only a stand-in was installed and it did not work (an old `tsc`,
            // say): what the user needs is the preferred one.
            if let Some(error) = error.take_if(|_| stand_in && expected) {
                return emit(LspEvent::Unavailable {
                    language_id: target.id,
                    command: preferred,
                    error,
                });
            }
            emit(LspEvent::Exited {
                language_id: target.id,
                error,
            });
        });
        Slot::Running(tx, task)
    }

    /// Names of languages with a running server.
    pub fn running(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .servers
            .iter()
            .filter(|(_, s)| matches!(s, Slot::Running(..)))
            .map(|(k, _)| k.clone())
            .collect();
        v.sort();
        v
    }

    /// Shuts every server down (bounded by `timeout`) and stops the runtime.
    pub fn shutdown(mut self, timeout: Duration) {
        let tasks: Vec<_> = self
            .servers
            .drain()
            .filter_map(|(_, s)| match s {
                Slot::Running(tx, task) => {
                    let _ = tx.try_send(ClientMsg::Shutdown);
                    Some(task)
                }
                Slot::Unavailable => None,
            })
            .collect();
        self.rt.block_on(async {
            let _ = tokio::time::timeout(timeout, async {
                for t in tasks {
                    let _ = t.await;
                }
            })
            .await;
        });
        self.rt.shutdown_timeout(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn one(command: &str, args: &[&str]) -> ServerConfig {
        ServerConfig {
            command: command.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            fallbacks: Vec::new(),
            expected: true,
        }
    }

    #[cfg(unix)]
    #[test]
    fn falls_back_to_the_next_installed_server() {
        let (events, emit) = collector();
        let mut m = LspManager::with_resolver("/", emit, |id| {
            let missing = |command: &str| ServerCommand {
                command: command.into(),
                args: Vec::new(),
            };
            let mut c = one("clycody-no-such-server", &[]);
            c.fallbacks.push(missing("clycody-nor-this-one"));
            c.expected = id != "markdown";
            if id == "python" {
                c.fallbacks.push(ServerCommand {
                    command: "sleep".into(),
                    args: vec!["30".into()],
                });
            }
            Some(c)
        })
        .unwrap();
        for id in ["python", "markdown", "go"] {
            m.send(id, LspCommand::DidClose { path: "/x".into() });
        }
        assert_eq!(m.running(), ["python"]);
        let ev = events.lock().unwrap().clone();
        // Once, naming the preferred one; nothing about Markdown.
        assert!(
            matches!(&ev[..], [LspEvent::Unavailable { language_id, command, .. }]
                if language_id == "go" && command == "clycody-no-such-server"),
            "{ev:?}"
        );
        m.shutdown(Duration::from_millis(200));
    }

    #[cfg(unix)]
    #[test]
    fn a_stand_in_that_fails_points_to_the_preferred_server() {
        let (events, emit) = collector();
        let mut m = LspManager::with_resolver("/", emit, |_| {
            let mut c = one("clycody-no-such-server", &[]);
            c.fallbacks.push(ServerCommand {
                command: "false".into(),
                args: Vec::new(),
            });
            Some(c)
        })
        .unwrap();
        m.send("typescript", LspCommand::DidClose { path: "/x".into() });
        let t = std::time::Instant::now();
        while events.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ev = events.lock().unwrap().clone();
        assert!(
            matches!(&ev[..], [LspEvent::Unavailable { command, .. }]
                if command == "clycody-no-such-server"),
            "{ev:?}"
        );
        m.shutdown(Duration::from_millis(200));
    }

    fn collector() -> (
        Arc<Mutex<Vec<LspEvent>>>,
        impl Fn(LspEvent) + Send + Sync + 'static,
    ) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        (events, move |e| sink.lock().unwrap().push(e))
    }

    #[test]
    fn missing_binary_is_reported_once() {
        let (events, emit) = collector();
        let mut m =
            LspManager::with_resolver("/", emit, |_| Some(one("clycody-no-such-server", &[])))
                .unwrap();
        let cmd = LspCommand::DidClose {
            path: "/x.rs".into(),
        };
        m.send("rust", cmd.clone());
        m.send("rust", cmd.clone());
        m.send("cobol", cmd);
        m.send(
            "rust",
            LspCommand::Request(crate::Request {
                id: 9,
                kind: crate::RequestKind::Hover,
                path: "/x.rs".into(),
                line: 0,
                col: 0,
                line_text: String::new(),
            }),
        );
        assert!(m.running().is_empty());
        assert!(
            events.lock().unwrap().iter().any(|e| matches!(
                e,
                LspEvent::Response {
                    id: 9,
                    result: Err(_)
                }
            )),
            "a request always gets an answer"
        );
        let ev = events.lock().unwrap().clone();
        assert_eq!(
            ev.iter()
                .filter(|e| matches!(e, LspEvent::Unavailable { .. }))
                .count(),
            2,
            "{ev:?}"
        );
        m.shutdown(Duration::from_millis(100));
    }

    #[cfg(unix)]
    #[test]
    fn early_exit_reports_stderr() {
        let (events, emit) = collector();
        let mut m = LspManager::with_resolver("/", emit, |_| {
            Some(one(
                "sh",
                &[
                    "-c",
                    "echo 'error: Unknown binary rust-analyzer' >&2; exit 1",
                ],
            ))
        })
        .unwrap();
        m.send(
            "rust",
            LspCommand::DidClose {
                path: "/x.rs".into(),
            },
        );
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, LspEvent::Exited { .. }))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let ev = events.lock().unwrap().clone();
        assert!(
            ev.iter().any(|e| matches!(e, LspEvent::Exited { error: Some(msg), .. } if msg.contains("Unknown binary"))),
            "{ev:?}"
        );
        m.shutdown(Duration::from_millis(200));
    }

    #[test]
    fn unknown_language_is_ignored() {
        let (events, emit) = collector();
        let mut m = LspManager::new("/", emit).unwrap();
        m.send(
            "cobol",
            LspCommand::DidClose {
                path: "/x.cob".into(),
            },
        );
        assert!(events.lock().unwrap().is_empty());
        m.shutdown(Duration::from_millis(100));
    }

    /// A real process speaking LSP: a tiny shell script would need a JSON
    /// parser, so use `cat` as a server that never answers and check that
    /// shutdown is still bounded.
    #[cfg(unix)]
    #[test]
    fn unresponsive_server_shutdown_is_bounded() {
        let (_events, emit) = collector();
        let mut m = LspManager::with_resolver("/", emit, |_| Some(one("sleep", &["30"]))).unwrap();
        m.send(
            "rust",
            LspCommand::DidClose {
                path: "/x.rs".into(),
            },
        );
        assert_eq!(m.running(), vec!["rust".to_string()]);
        let t = std::time::Instant::now();
        m.shutdown(Duration::from_millis(1500));
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "took {:?}",
            t.elapsed()
        );
    }
}
