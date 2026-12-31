//! Programs on pseudo-terminals.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use crossbeam_channel::{Sender, unbounded};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::TermId;

/// What a running session reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermEvent {
    /// The program wrote to its terminal.
    Output {
        /// Session.
        id: TermId,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// The program ended (or could not start).
    Exited {
        /// Session.
        id: TermId,
        /// Exit code, if it ran.
        code: Option<u32>,
        /// Why it could not start.
        error: Option<String>,
    },
}

/// How to start a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnSpec {
    /// Program, found on `PATH`; `None` runs the user's shell.
    pub command: Option<String>,
    /// Arguments.
    pub args: Vec<String>,
    /// Working directory.
    pub cwd: PathBuf,
    /// Rows.
    pub rows: u16,
    /// Columns.
    pub cols: u16,
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    input: Sender<Vec<u8>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

type Emit = Arc<dyn Fn(TermEvent) + Send + Sync>;

/// Runs sessions; dropping it ends them all.
pub struct PtyManager {
    sessions: HashMap<TermId, Session>,
    emit: Emit,
}

impl std::fmt::Debug for PtyManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtyManager")
            .field("sessions", &self.sessions.len())
            .finish_non_exhaustive()
    }
}

impl PtyManager {
    /// Events are delivered to `emit`, from the sessions' own threads.
    pub fn new(emit: impl Fn(TermEvent) + Send + Sync + 'static) -> Self {
        Self {
            sessions: HashMap::new(),
            emit: Arc::new(emit),
        }
    }

    /// Starts session `id`. Failure is reported as [`TermEvent::Exited`].
    pub fn spawn(&mut self, id: TermId, spec: SpawnSpec) {
        if let Err(error) = self.try_spawn(id, &spec) {
            (self.emit)(TermEvent::Exited {
                id,
                code: None,
                error: Some(error),
            });
        }
    }

    fn try_spawn(&mut self, id: TermId, spec: &SpawnSpec) -> Result<(), String> {
        let size = PtySize {
            rows: spec.rows.max(1),
            cols: spec.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|e| format!("cannot open a terminal: {e}"))?;
        let mut cmd = match &spec.command {
            Some(program) => {
                let mut c = CommandBuilder::new(program);
                c.args(&spec.args);
                c
            }
            None => CommandBuilder::new_default_prog(),
        };
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "clycody");
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| {
            let what = spec.command.as_deref().unwrap_or("the shell");
            format!("cannot start {what}: {e}")
        })?;
        // The child holds its own copy; ours would keep the PTY open after it exits.
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        let emit = self.emit.clone();
        thread::Builder::new()
            .name(format!("clycody-pty-{}", id.0))
            .spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => emit(TermEvent::Output {
                            id,
                            bytes: buf[..n].to_vec(),
                        }),
                    }
                }
                let code = child.wait().ok().map(|s| s.exit_code());
                emit(TermEvent::Exited {
                    id,
                    code,
                    error: None,
                });
            })
            .map_err(|e| e.to_string())?;

        // Writes go through a thread so a program that stops reading never
        // blocks the UI.
        let (input, rx) = unbounded::<Vec<u8>>();
        thread::Builder::new()
            .name(format!("clycody-pty-in-{}", id.0))
            .spawn(move || {
                for bytes in rx {
                    if writer
                        .write_all(&bytes)
                        .and_then(|()| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        self.sessions.insert(
            id,
            Session {
                master: pair.master,
                input,
                killer,
            },
        );
        Ok(())
    }

    /// Sends input to session `id`.
    pub fn write(&self, id: TermId, bytes: Vec<u8>) {
        if let Some(s) = self.sessions.get(&id) {
            let _ = s.input.send(bytes);
        }
    }

    /// Tells session `id` its new size.
    pub fn resize(&self, id: TermId, rows: u16, cols: u16) {
        if let Some(s) = self.sessions.get(&id) {
            let _ = s.master.resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    /// Ends session `id`, or forgets it after its `Exited` event (the event
    /// still arrives for a running one).
    pub fn kill(&mut self, id: TermId) {
        if let Some(mut s) = self.sessions.remove(&id) {
            let _ = s.killer.kill();
        }
    }

    /// Running sessions.
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    /// No running session.
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}

impl Drop for PtyManager {
    fn drop(&mut self) {
        for (_, mut s) in self.sessions.drain() {
            let _ = s.killer.kill();
        }
    }
}

/// Full path of `program` if it is on `PATH` (or is a path to a file).
pub fn find_program(program: &str) -> Option<PathBuf> {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(str::to_lowercase)
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&path).find_map(|dir| {
        exts.iter().find_map(|ext| {
            let candidate = dir.join(format!("{program}{ext}"));
            candidate.is_file().then_some(candidate)
        })
    })
}
