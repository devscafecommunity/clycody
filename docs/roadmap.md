# Roadmap

Scope discipline: no debugger, Markdown preview, 3-way merge or git graph before the agent phase
ships. Each item below is meant to land as one focused PR against `main` (see
[development.md](development.md) for the workflow and the quality gate).

## Phase 0: Scaffold ✅

Cargo workspace, crate boundaries, design docs, CI. (#1)

## Phase 1: Usable MVP ✅

- [x] `clycody-core`: rope buffer, versions, undo groups, save, cursor motions, edit ops, fold projection (#2)
- [x] `clycody-layout`: split tree, tabs, docks, hit-map, cua keymap, palette model + fuzzy ranking (#2)
- [x] `clycody-tui`: terminal guard, reader thread, frame-paced loop, keyboard + SGR mouse (#3/#4)
- [x] File explorer dock (gitignore-aware), fuzzy file palette, command palette, go to line (#3/#4)
- [x] tree-sitter highlighting (Rust, Python, JS/JSX, TS/TSX, JSON, TOML, Bash; incremental, visible range only) (#5)
- [x] LSP diagnostics (rust-analyzer and other stdio servers): gutter marks, underlines, problems panel, F8 navigation (#6)

## Phase 2: Daily driver

Suggested order. Earlier items unblock later ones.

1. **Config layering + hot reload**: design in [config.md](config.md).
   - Add `serde` + `toml` and a config module in `clycody-cli` (or a small `clycody-config` crate): `PartialConfig` → `EffectiveConfig`.
   - Layers: defaults → `$XDG_CONFIG_HOME/clycody/config.toml` → `.clycody/config.toml` (safe subset until workspace trust exists) → CLI flags.
   - Wire `editor.*` into `EditorConfig`, `layout.*` into `LayoutConfig`, `[[keymap.overrides]]` via `Keymap::bind`, and `[lsp.<lang>]` to replace `default_server`. Use `LspManager::with_resolver`, which already takes a custom table.
   - Hot reload: watch with a debounced background thread → `AppEvent::ConfigReloaded`. Keep the last good config on errors.
2. **Go to definition / references, hover, completion** in `clycody-lsp/src/client.rs`.
   - Add request/response with ids (the session has only notifications today) and an `LspCommand::Request { id, kind }` → `LspEvent::Response`.
   - Actions: `lsp.goto_def` (F12), `lsp.refs` (Shift+F12, results in the bottom dock), hover popup, completion popup (overlay in the `HitMap` like the palette).
   - Switch to incremental `didChange` (ranges in the negotiated position encoding).
3. **Folding (AST + indent)**: `FoldState` and its projection already exist in `clycody-core/src/fold.rs`.
   - Produce `FoldRegion`s from tree-sitter (block nodes per language) with an indent fallback.
   - Render via `FoldState::visible_lines`, add a fold gutter `HitTarget`, and add fold actions plus the `editor.fold_mode` config.
4. **Full command palette**: add `@` document symbols (tree-sitter outline or LSP `documentSymbol`) to `clycody-layout/src/palette.rs::Mode`, with preview-on-highlight (transient tab).
5. **Session snapshot + WAL recovery**: design in [session-recovery.md](session-recovery.md). Persist layout and tabs to `session.toml`, write the per-doc WAL, and show the restore banner.
6. **`vim-lite` preset**: Normal/Insert/Visual modes in the editor input handler (`clycody-tui/src/editor.rs`); same layout/agent chords as `cua`.

Also planned for Phase 2:

- [x] Unified diagnostics panel (#6)
- [ ] Go to definition / references, hover, completion
- [ ] Folding (AST + indent)
- [ ] Config layering + hot reload, keymap overrides
- [ ] Full command palette (`>`, `@`, `:`)
- [ ] Session snapshot + WAL recovery
- [ ] `vim-lite` preset
- [ ] New file / rename / delete from the explorer and the palette (today only existing files can be opened)
- [ ] Find / replace in file (`Ctrl+F` / `Ctrl+H`) and workspace search (results in the bottom dock)
- [ ] Integrated terminal tab in the bottom dock (PTY)
- [ ] Multiple cursors (`Ctrl+D`, `Alt+Click`)
- [ ] Git gutter (added/modified/deleted lines) and branch in the status bar

## Phase 3: Native agents

Design in [protocol-agent.md](protocol-agent.md) and [cli-lifecycle.md](cli-lifecycle.md).

- [ ] Workspace trust store (needed before project configs can enable agent drivers)
- [x] Agent-neutral interface: profiles, commands and events (`clycody-agent/src/driver.rs`)
- [ ] ACP driver (opencode, Gemini, Copilot, and Claude Code / Codex through adapters)
- [ ] Terminal driver for any other CLI (needs the PTY tab of Phase 2)
- [ ] Agent profiles in the config
- [ ] Context manifest + redaction (deny globs, byte budgets)
- [ ] Hunk review UI (Ready / Shifted / Conflicted), single undo group per pass (`EditSource::AgentJob` already exists in `clycody-core`)
- [ ] Command sandbox, approval policies, audit ledger

## Known limitations and tech debt

| Area | Today | Fix |
|---|---|---|
| Undo/redo + tree-sitter | full re-parse after undo/redo (79 ms on a 9k-line file) | expose undo/redo edits from `DocumentBuffer` and feed them to `Syntax::edit` |
| LSP sync | full text on every debounced change (120 ms) | incremental sync (Phase 2 item 2) |
| LSP servers | hard-coded table in `clycody_lsp::default_server` | config (Phase 2 item 1) |
| Multiple views of one doc | other views' cursors shift with each edit, but their scroll does not | map scroll anchors through edits |
| Explorer | no file operations, no file watching | Phase 2 + a debounced watcher |
| Column math | goal column is counted in chars, not display cells (drifts on up/down across tabs and wide chars) | track the goal in display columns |
| `Ctrl+Shift+…` chords | need the kitty keyboard protocol | keep non-shift fallbacks (F1, palette) for every action |
| Async | the event loop uses threads + crossbeam; tokio only lives inside `LspManager` | fine for now; revisit when agents need streaming |
| Workspace trust / config / sessions | not implemented; `clycody-cli` only parses args and wires things up | Phase 2/3 |
| rust-analyzer via rustup | the rustup proxy fails if the component is missing in the *default* toolchain (the repo pins `stable`) | `rustup component add rust-analyzer` for the default toolchain; clycody now shows the server's stderr when it dies |

## Conventions

- `main` is the only long-lived branch; every PR targets `main` directly (no stacked bases).
- Every PR runs the gate (`cargo fmt --check`, clippy `-D warnings`, tests) and updates this file plus the README keys table when behaviour changes.
