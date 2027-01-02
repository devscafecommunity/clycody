//! Event loop: a terminal reader thread and a file indexer feed a bounded
//! channel; the UI thread drains bursts, then renders at most once per frame
//! budget. Rendering never waits on I/O.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clycody_config::{Loaded, Watcher};
use clycody_lsp::{LspCommand, LspEvent};
use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use crossterm::event;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::app::{App, IndexRequest};
use crate::db_ui::{DbEvent, Pool};
use crate::docker_ui::{self, DockerEvent, DockerRequest};
use crate::format::{self, FormatError, FormatJob};
use crate::input::{InputEvent, MouseKind, translate};
use crate::search::{self, SearchBatch, SearchRequest};
use crate::terminal::TerminalGuard;
use crate::view;
use crate::walk::{FileIndex, index_files};
use crate::watch::{self, Folders};

/// Events delivered to the UI thread.
#[derive(Debug)]
pub enum AppEvent {
    /// User input.
    Input(InputEvent),
    /// Workspace files found for an index request.
    FileIndex(u64, FileIndex),
    /// Language-server event.
    Lsp(LspEvent),
    /// Workspace search results.
    Search(SearchBatch),
    /// A database answered.
    Db(DbEvent),
    /// Docker answered.
    Docker(DockerEvent),
    /// A formatter finished.
    Format(FormatJob, Result<String, FormatError>),
    /// Another program changed a folder open in the explorer.
    FoldersChanged,
    /// The config files changed.
    ConfigReloaded(Box<Loaded>),
    /// Answer from git.
    Git(clycody_git::Event),
    /// Output or exit of a terminal session.
    Term(clycody_term::TermEvent),
    /// The terminal stopped delivering input.
    InputClosed,
}

/// Minimum time between frames (~120 Hz).
pub const FRAME_BUDGET: Duration = Duration::from_millis(8);
const MAX_EVENTS_PER_SLICE: usize = 256;
const IDLE_TICK: Duration = Duration::from_millis(500);
/// Poll interval for config files; a change must survive one interval.
const CONFIG_POLL: Duration = Duration::from_millis(200);
const MAX_INDEXED_FILES: usize = 100_000;

fn spawn_reader(tx: Sender<AppEvent>, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("clycody-input".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match event::poll(Duration::from_millis(50)) {
                    Ok(true) => match event::read() {
                        Ok(ev) => {
                            if let Some(input) = translate(ev) {
                                if tx.send(AppEvent::Input(input)).is_err() {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    },
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
            // Other threads keep the channel open, so say it explicitly.
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(AppEvent::InputClosed);
            }
        })
        .expect("spawn input thread")
}

fn spawn_indexer(tx: Sender<AppEvent>, root: std::path::PathBuf, req: IndexRequest) {
    let _ = thread::Builder::new()
        .name("clycody-index".into())
        .spawn(move || {
            let send = |index| {
                let _ = tx.send(AppEvent::FileIndex(req.id, index));
            };
            let partial = |index| {
                // The list there is now is better than half of the new one.
                if !req.again {
                    send(index);
                }
            };
            send(index_files(
                &root,
                MAX_INDEXED_FILES,
                req.hide_ignored,
                partial,
            ));
        });
}

/// Runs a workspace search; starting another one cancels it.
fn spawn_docker(tx: Sender<AppEvent>, req: DockerRequest) {
    let _ = thread::Builder::new()
        .name("clycody-docker".into())
        .spawn(move || {
            let _ = tx.send(AppEvent::Docker(docker_ui::run(req)));
        });
}

fn spawn_format(tx: Sender<AppEvent>, job: FormatJob) {
    let _ = thread::Builder::new()
        .name("clycody-format".into())
        .spawn(move || {
            let result = format::run(&job);
            let _ = tx.send(AppEvent::Format(job, result));
        });
}

fn spawn_search(tx: Sender<AppEvent>, req: SearchRequest, latest: Arc<AtomicU64>) {
    latest.store(req.id, Ordering::Relaxed);
    let _ = thread::Builder::new()
        .name("clycody-search".into())
        .spawn(move || {
            search::run(&req, &latest, |batch| {
                tx.send(AppEvent::Search(batch)).is_ok()
            });
        });
}

/// Runs git requests one after another. The thread ends with the sender.
fn spawn_git(tx: Sender<AppEvent>, root: std::path::PathBuf) -> Sender<clycody_git::Request> {
    let (requests, queue) = crossbeam_channel::unbounded();
    let _ = thread::Builder::new()
        .name("clycody-git".into())
        .spawn(move || {
            for req in queue {
                clycody_git::run(&root, req, |ev| {
                    let _ = tx.send(AppEvent::Git(ev));
                });
            }
        });
    requests
}

/// Watches the folders it is sent. The thread ends with the sender.
fn spawn_folder_watcher(tx: Sender<AppEvent>) -> Sender<Folders> {
    let (folders, queue) = crossbeam_channel::unbounded();
    let _ = thread::Builder::new()
        .name("clycody-folders".into())
        .spawn(move || {
            watch::run(&queue, || drop(tx.send(AppEvent::FoldersChanged)));
        });
    folders
}

fn spawn_config_watcher(tx: Sender<AppEvent>, mut watcher: Watcher, stop: Arc<AtomicBool>) {
    let _ = thread::Builder::new()
        .name("clycody-config".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(CONFIG_POLL);
                let Some(loaded) = watcher.poll() else {
                    continue;
                };
                if tx.send(AppEvent::ConfigReloaded(Box::new(loaded))).is_err() {
                    break;
                }
            }
        });
}

/// Applies an event; consecutive drags collapse to the latest.
fn apply(app: &mut App, ev: AppEvent, pending_drag: &mut Option<InputEvent>) {
    match ev {
        AppEvent::Input(input @ InputEvent::Mouse(m)) if matches!(m.kind, MouseKind::Drag(_)) => {
            *pending_drag = Some(input);
        }
        AppEvent::Input(input) => {
            if let Some(d) = pending_drag.take() {
                app.handle(d);
            }
            app.handle(input);
        }
        AppEvent::FileIndex(id, index) => app.index_done(id, index),
        AppEvent::Search(batch) => app.search_batch(batch),
        AppEvent::Format(job, result) => app.format_done(&job, result),
        AppEvent::Lsp(ev) => {
            if let Some(d) = pending_drag.take() {
                app.handle(d);
            }
            app.handle_lsp(ev);
        }
        AppEvent::FoldersChanged => app.explorer.refresh(),
        AppEvent::ConfigReloaded(loaded) => app.reload_config(*loaded),
        AppEvent::Git(ev) => app.git_event(ev),
        AppEvent::Db(ev) => app.db_event(ev),
        AppEvent::Docker(ev) => app.docker_event(ev),
        AppEvent::Term(ev) => app.term_event(ev),
        AppEvent::InputClosed => app.should_quit = true,
    }
}

/// Hands the app's terminal requests to the PTY manager.
fn drain_terms(app: &mut App, ptys: &mut clycody_term::PtyManager) {
    use crate::sessions::TermRequest;
    for req in std::mem::take(&mut app.term_out) {
        match req {
            TermRequest::Spawn { id, spec } => ptys.spawn(id, spec),
            TermRequest::Input { id, bytes } => ptys.write(id, bytes),
            TermRequest::Resize { id, rows, cols } => ptys.resize(id, rows, cols),
            TermRequest::Kill { id } => ptys.kill(id),
        }
    }
}

/// Runs the editor until the user quits. `watcher` drives config hot reload.
pub fn run(mut app: App, watcher: Watcher) -> io::Result<()> {
    let guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    let (tx, rx) = bounded::<AppEvent>(1024);
    let stop = Arc::new(AtomicBool::new(false));
    let reader = spawn_reader(tx.clone(), stop.clone());
    spawn_config_watcher(tx.clone(), watcher, stop.clone());
    // Language servers run on their own runtime; events come back through the channel.
    let mut lsp = if std::env::var_os("CLYCODY_NO_LSP").is_some() {
        None
    } else {
        let tx = tx.clone();
        // CLYCODY_LSP_LOG=<file> appends every server event, for troubleshooting.
        let log = std::env::var_os("CLYCODY_LSP_LOG").map(std::path::PathBuf::from);
        let settings = app.settings().clone();
        let emit = move |ev| {
            if let Some(path) = &log {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(f, "{ev:?}");
                }
            }
            let _ = tx.send(AppEvent::Lsp(ev));
        };
        clycody_lsp::LspManager::with_resolver(app.root.clone(), emit, move |id| {
            settings.servers(id)
        })
        .ok()
    };
    // Terminal sessions: processes on their own threads, output through the channel.
    let mut ptys = {
        let tx = tx.clone();
        clycody_term::PtyManager::new(move |ev| {
            let _ = tx.send(AppEvent::Term(ev));
        })
    };
    let mut databases = Pool::default();
    let latest_search = Arc::new(AtomicU64::new(0));
    let git = spawn_git(tx.clone(), app.root.clone());
    let folders = spawn_folder_watcher(tx.clone());

    let mut dirty = true;
    let mut last_render = Instant::now() - FRAME_BUDGET;
    let result = loop {
        app.flush_lsp(Instant::now());
        for req in std::mem::take(&mut app.io_out) {
            match (lsp.as_mut(), req.cmd) {
                (Some(m), cmd) => m.send(&req.language_id, cmd),
                (None, LspCommand::Request(r)) => app.handle_lsp(LspEvent::Response {
                    id: r.id,
                    result: Err("language servers are disabled".into()),
                }),
                (None, _) => {}
            }
        }
        drain_terms(&mut app, &mut ptys);
        app.git_tick(Instant::now());
        for req in app.git_out.drain(..) {
            let _ = git.send(req);
        }
        if let Some(open) = app.explorer.to_watch() {
            let _ = folders.send(open);
        }
        if let Some(req) = app.index_out.take() {
            spawn_indexer(tx.clone(), app.root.clone(), req);
        }
        for req in app.db_out.drain(..) {
            let tx = tx.clone();
            databases.send(req, move |ev| drop(tx.send(AppEvent::Db(ev))));
        }
        for req in app.docker_out.drain(..) {
            spawn_docker(tx.clone(), req);
        }
        if let Some(job) = app.format_out.take() {
            spawn_format(tx.clone(), job);
        }
        if let Some(req) = app.search_out.take() {
            spawn_search(tx.clone(), req, latest_search.clone());
        }
        if dirty && last_render.elapsed() >= FRAME_BUDGET {
            let drawn = terminal.draw(|f| {
                let a = f.area();
                app.prepare(clycody_layout::Rect::new(a.x, a.y, a.width, a.height));
                view::render(f, &app);
            });
            if let Err(e) = drawn {
                break Err(e);
            }
            if !app.outbox.is_empty() {
                let mut out = io::stdout();
                for seq in app.outbox.drain(..) {
                    let _ = out.write_all(seq.as_bytes());
                }
                let _ = out.flush();
            }
            dirty = false;
            last_render = Instant::now();
            // Drawing may resize the terminals.
            drain_terms(&mut app, &mut ptys);
            // And the Git tab may want another diff.
            for req in app.git_out.drain(..) {
                let _ = git.send(req);
            }
        }
        let mut timeout = if dirty {
            FRAME_BUDGET.saturating_sub(last_render.elapsed())
        } else {
            IDLE_TICK
        };
        if let Some(deadline) = app.next_deadline() {
            timeout = timeout.min(deadline.saturating_duration_since(Instant::now()));
        }
        match rx.recv_timeout(timeout) {
            Ok(ev) => {
                let mut pending_drag = None;
                apply(&mut app, ev, &mut pending_drag);
                for _ in 1..MAX_EVENTS_PER_SLICE {
                    match rx.try_recv() {
                        Ok(ev) => apply(&mut app, ev, &mut pending_drag),
                        Err(_) => break,
                    }
                }
                if let Some(d) = pending_drag {
                    app.handle(d);
                }
                dirty = true;
            }
            Err(RecvTimeoutError::Timeout) => dirty |= app.tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
        if app.should_quit {
            break Ok(());
        }
    };

    stop.store(true, Ordering::Relaxed);
    let _ = reader.join();
    drop(terminal);
    drop(guard);
    // Ends every shell and agent still running.
    drop(ptys);
    // After the terminal is restored, so a slow server never holds the screen.
    if let Some(m) = lsp {
        m.shutdown(Duration::from_secs(1));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Button, MouseInput};
    use clycody_layout::Mods;

    #[test]
    fn drags_coalesce_to_latest() {
        let dir = std::env::temp_dir().join(format!("clycody-loop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new(&dir);
        let drag = |col| {
            AppEvent::Input(InputEvent::Mouse(MouseInput {
                kind: MouseKind::Drag(Button::Left),
                col,
                row: 0,
                mods: Mods::NONE,
            }))
        };
        let mut pending = None;
        apply(&mut app, drag(1), &mut pending);
        apply(&mut app, drag(5), &mut pending);
        assert!(matches!(pending, Some(InputEvent::Mouse(m)) if m.col == 5));
        apply(
            &mut app,
            AppEvent::Input(InputEvent::Resize(10, 10)),
            &mut pending,
        );
        assert!(pending.is_none(), "flushed before the next non-drag event");
        apply(
            &mut app,
            AppEvent::FileIndex(
                0,
                FileIndex {
                    files: vec!["a.rs".into()],
                    ..Default::default()
                },
            ),
            &mut pending,
        );
        assert!(app.files_ready);
        let mut loaded = Loaded::default();
        loaded.config.editor.tab_size = 7;
        apply(
            &mut app,
            AppEvent::ConfigReloaded(Box::new(loaded)),
            &mut pending,
        );
        assert_eq!(app.cfg.tab_width, 7);
        apply(&mut app, AppEvent::InputClosed, &mut pending);
        assert!(app.should_quit);
    }
}
