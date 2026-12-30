//! Event loop: a terminal reader thread and a file indexer feed a bounded
//! channel; the UI thread drains bursts, then renders at most once per frame
//! budget. Rendering never waits on I/O.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use crossterm::event;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::app::App;
use crate::explorer::index_files;
use crate::input::{InputEvent, MouseKind, translate};
use crate::terminal::TerminalGuard;
use crate::view;

/// Events delivered to the UI thread.
#[derive(Debug)]
pub enum AppEvent {
    /// User input.
    Input(InputEvent),
    /// Workspace file index finished.
    FileIndex(Vec<String>),
    /// Language-server event.
    Lsp(clycody_lsp::LspEvent),
}

/// Minimum time between frames (~120 Hz).
pub const FRAME_BUDGET: Duration = Duration::from_millis(8);
const MAX_EVENTS_PER_SLICE: usize = 256;
const IDLE_TICK: Duration = Duration::from_millis(500);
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
        })
        .expect("spawn input thread")
}

fn spawn_indexer(tx: Sender<AppEvent>, root: std::path::PathBuf) {
    let _ = thread::Builder::new()
        .name("clycody-index".into())
        .spawn(move || {
            let files = index_files(&root, MAX_INDEXED_FILES);
            let _ = tx.send(AppEvent::FileIndex(files));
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
        AppEvent::FileIndex(files) => app.set_files(files),
        AppEvent::Lsp(ev) => {
            if let Some(d) = pending_drag.take() {
                app.handle(d);
            }
            app.handle_lsp(ev);
        }
    }
}

/// Runs the editor until the user quits.
pub fn run(mut app: App) -> io::Result<()> {
    let guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;

    let (tx, rx) = bounded::<AppEvent>(1024);
    let stop = Arc::new(AtomicBool::new(false));
    let reader = spawn_reader(tx.clone(), stop.clone());
    spawn_indexer(tx.clone(), app.root.clone());
    // Language servers run on their own runtime; events come back through the channel.
    let mut lsp = if std::env::var_os("CLYCODY_NO_LSP").is_some() {
        None
    } else {
        let tx = tx.clone();
        // CLYCODY_LSP_LOG=<file> appends every server event, for troubleshooting.
        let log = std::env::var_os("CLYCODY_LSP_LOG").map(std::path::PathBuf::from);
        clycody_lsp::LspManager::new(app.root.clone(), move |ev| {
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
        })
        .ok()
    };
    drop(tx);

    let mut dirty = true;
    let mut last_render = Instant::now() - FRAME_BUDGET;
    let result = loop {
        app.flush_lsp(Instant::now());
        for req in app.io_out.drain(..) {
            if let Some(m) = lsp.as_mut() {
                m.send(&req.language_id, req.cmd);
            }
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
            AppEvent::FileIndex(vec!["a.rs".into()]),
            &mut pending,
        );
        assert!(app.files_ready);
    }
}
