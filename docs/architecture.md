# Architecture

## Golden rule

Isolate the editing core and layout from any terminal, LSP or agent crate. Swapping the render
backend or the agent driver must not touch buffers, folding or keybindings.

## Crate boundaries

```
clycody-cli ──► clycody-tui ──► clycody-layout ──► clycody-core
     │               │
     ├───────────────┴──► clycody-config ──► clycody-layout, clycody-lsp
     │               (no LSP wire types, no shell exec)
     ├──► clycody-syntax ──► clycody-core
     ├──► clycody-lsp    ──► clycody-core
     ├──► clycody-agent  ──► clycody-core
     └──► clycody-term   ──► clycody-layout (keys)
```

| Crate | Owns | Must NOT depend on |
|---|---|---|
| `clycody-core` | `DocId`, `DocVersion`, text buffer, undo/redo groups, `PatchHunk` rebase & conflict checks | tui, lsp, agent, tokio |
| `clycody-syntax` | Incremental tree-sitter parses, highlight spans, fold regions, outlines | tui, agent |
| `clycody-layout` | Split tree, tab groups, docks, `Rect` hit-testing, keymap resolution | lsp, agent, terminal I/O |
| `clycody-lsp` | Framing, server lifecycle, `didChange` debounce, versioned diagnostics/refs | tui, layout |
| `clycody-config` | TOML schema, layer merge, validation, change detection | tui, agent |
| `clycody-agent` | Driver trait, redaction, `ContextManifest`, approval & sandbox | tui cell/ANSI types |
| `clycody-ssh` | Reads the SSH configuration and builds `ssh` command lines; starts nothing | tui, ratatui, crossterm |
| `clycody-db` | Connects to databases, reads and changes rows (blocking; a thread for each connection) | tui, ratatui, crossterm |
| `clycody-docker` | Runs the `docker` program and reads its output (blocking; called from threads of their own) | tui, ratatui, crossterm |
| `clycody-git` | Runs the `git` program and reads its output (blocking; called from a worker thread) | tui, ratatui, crossterm |
| `clycody-term` | PTY processes (own threads, events through a callback), terminal emulator, key/paste/mouse encoding | tui, ratatui, crossterm |
| `clycody-tui` | Terminal reader, `AppEvent`/`IoCommand` channels, rendering, diff review UI | LSP wire types, raw shell exec |
| `clycody-cli` | Flags, runtime + UI thread wiring, shutdown | business logic |

Rules:

- **No circular edges.** `clycody-core` stays pure so conflict/undo tests run in milliseconds.
- **IDs over cross-refs.** Pass `DocId`, `PaneId`, `AgentJobId`, `HunkId` between crates — no `Arc<Mutex<…>>` graphs.
- **Grammars behind features.** Optional tree-sitter languages are Cargo features of `clycody-syntax`.

## Threading model

The render loop never awaits I/O and never waits on locks held by background workers.

```
[Terminal reader thread]        [tokio runtime]                 [CPU pool]
 crossterm events                LSP client                      tree-sitter parses
 SGR mouse / key decode          agent streams                   fuzzy index
        │                        child processes                 hunk diffs
        ▼                               │                              │
 bounded channel  ◄─────── AppEvent ────┴──────────────────────────────┘
        │
        ▼
[UI / render thread]
 coalesce bursts → update state → render on dirty + frame budget
        │
        ├── IoCommand ──► LSP didChange / didSave
        └── IoCommand ──► agent prompt / cancel / approve hunk
```

- **UI thread** (dedicated OS thread): owns the terminal, hit-map, cursor/selection state, frame pacing.
- **Async runtime** (tokio): owns LSP sockets, child processes and agent streams; converts wire
  traffic into compact `AppEvent`s.
- **Compute pool** (`spawn_blocking` / rayon): parses, indexing, diffs.

### Event flow

- **Inbound (`AppEvent` → UI):** drain up to `MAX_EVENTS_PER_SLICE` events per wakeup, apply all
  deltas, render once. 40 agent tokens in one 8 ms window = one frame.
- **Outbound (`IoCommand` → I/O):** debounce `didChange` (50–150 ms) and tag with document
  version so stale responses never clobber newer edits.
- **Wakeups:** use `crossbeam_channel::recv_timeout(remaining_budget)` so a continuous stream still
  renders on schedule (~120 Hz cap; immediate on key/mouse).

### Backpressure guardrails

- Bounded channels only (e.g. UI 1024, I/O 256). Never unbounded for agent token streams.
- Versioned state, not shared buffers: diagnostics/hunks for older versions are marked stale.
- One `CancellationToken` per `AgentJobId`; cancel kills the process group.
- Coalesce consecutive mouse `Move` events to the latest position.

## Core event types (sketch)

```rust
pub enum AppEvent {
    Input(InputEvent),
    LspDiagnostics { uri: String, version: i32, count: usize },
    LspReady { server: String },
    AgentChunk { job: AgentJobId, text: String },
    AgentPatchReady { job: AgentJobId, file_count: usize },
    AgentError { job: AgentJobId, message: String },
    ParseComplete { doc: DocId, version: u64, fold_regions: usize },
    ConfigReloaded(Box<Loaded>),
    TrustPrompt,
    Tick,
}

pub enum IoCommand {
    LspDidChange { doc: DocId, version: u64 },
    AgentPrompt { job: AgentJobId, prompt: String, active_doc: Option<DocId> },
    AgentCancel { job: AgentJobId },
    AgentApproveHunk { job: AgentJobId, hunk_id: u64 },
}
```

## Terminal backend

ratatui + crossterm. ratatui handles cell diffing; clycody keeps its own `HitMap` computed during
the layout pass so mouse and keyboard resolve against identical geometry.
