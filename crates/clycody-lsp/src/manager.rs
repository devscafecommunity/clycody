//! Owns the tokio runtime and one server process per language.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use crate::client::{self, ClientMsg, Emit};
use crate::{LspCommand, LspEvent, ServerConfig, default_server, server_key};

/// Maps a language id to the server that handles it.
pub type Resolver = Box<dyn Fn(&str) -> Option<ServerConfig> + Send>;

/// Stderr lines kept to explain a failed start.
const STDERR_TAIL: usize = 5;

enum Slot {
    Running(mpsc::Sender<ClientMsg>, tokio::task::JoinHandle<()>),
    Unavailable,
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
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let _guard = self.rt.enter();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                (self.emit)(LspEvent::Unavailable {
                    language_id: key.into(),
                    command: cfg.command,
                    error: e.to_string(),
                });
                return Slot::Unavailable;
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Slot::Unavailable;
        };
        // Drain stderr continuously (a full pipe would block the server) and
        // keep the tail to explain early exits.
        let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = tail.clone();
            self.rt.spawn(async move {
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
        let (tx, rx) = mpsc::channel(256);
        let (emit, root, key, name) = (
            self.emit.clone(),
            self.root.clone(),
            key.to_string(),
            cfg.command.clone(),
        );
        let task = self.rt.spawn(async move {
            let ready = client::run(
                BufReader::new(stdout),
                stdin,
                &root,
                key.clone(),
                name,
                rx,
                emit.clone(),
            )
            .await;
            // Give the server a moment to exit on its own, then make sure it is gone.
            if tokio::time::timeout(Duration::from_millis(500), child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
            // Let the stderr reader catch the last lines.
            tokio::time::sleep(Duration::from_millis(20)).await;
            let error = (!ready).then(|| {
                let t = tail.lock().unwrap_or_else(|e| e.into_inner());
                let text = t
                    .iter()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join(" | ");
                if text.is_empty() {
                    "exited during startup".to_string()
                } else {
                    text
                }
            });
            emit(LspEvent::Exited {
                language_id: key,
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
        let mut m = LspManager::with_resolver("/", emit, |_| {
            Some(ServerConfig {
                command: "clycody-no-such-server".into(),
                args: vec![],
            })
        })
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
            Some(ServerConfig {
                command: "sh".into(),
                args: vec![
                    "-c".into(),
                    "echo 'error: Unknown binary rust-analyzer' >&2; exit 1".into(),
                ],
            })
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
        let mut m = LspManager::with_resolver("/", emit, |_| {
            Some(ServerConfig {
                command: "sleep".into(),
                args: vec!["30".into()],
            })
        })
        .unwrap();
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
