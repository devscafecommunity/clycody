# Roadmap

Scope discipline: no debugger, Markdown preview, 3-way merge or git graph before the agent phase ships.

## Phase 0 — Scaffold ✅

Cargo workspace, crate boundaries, design docs, CI.

## Phase 1 — Usable MVP

- [x] `clycody-core`: rope buffer, versions, undo groups, save, cursor motions, edit ops, fold projection
- [x] `clycody-layout`: split tree, tabs, docks, hit-map, cua keymap, palette model + fuzzy ranking
- [x] `clycody-tui`: terminal guard, reader thread, frame-paced loop, keyboard + SGR mouse
- [x] File explorer dock (gitignore-aware), fuzzy file palette + command palette + go to line
- [x] tree-sitter highlighting (Rust, Python, JS/JSX, TS/TSX, JSON, TOML, Bash; incremental, visible range only)
- [x] LSP diagnostics (rust-analyzer and other stdio servers): gutter marks, underlines, problems panel, F8 navigation

## Phase 2 — Daily driver

- [x] Unified diagnostics panel
- [ ] Go to definition / references, hover, completion
- [ ] Folding (AST + indent)
- [ ] Config layering + hot reload, keymap overrides
- [ ] Full command palette (`>`, `@`, `:`)
- [ ] Session snapshot + WAL recovery
- [ ] `vim-lite` preset

## Phase 3 — Native agents

- [ ] Driver trait + stdio JSON-RPC driver
- [ ] Context manifest + redaction
- [ ] Hunk review UI, single undo group per pass
- [ ] Command sandbox, approval policies, audit ledger
- [ ] Workspace trust store
