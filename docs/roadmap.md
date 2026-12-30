# Roadmap

Scope discipline: no debugger, Markdown preview, 3-way merge or git graph before the agent phase ships.

## Phase 0 — Scaffold ✅

Cargo workspace, crate boundaries, design docs, CI.

## Phase 1 — Usable MVP

- [x] `clycody-core`: rope buffer, versions, undo groups, save, cursor motions, edit ops, fold projection
- [x] `clycody-layout`: split tree, tabs, docks, hit-map, cua keymap, palette model + fuzzy ranking
- [ ] `clycody-tui`: terminal guard, reader thread, frame-paced loop, keyboard + SGR mouse
- [ ] File explorer dock, fuzzy file palette
- [ ] tree-sitter highlighting for one language
- [ ] One LSP (rust-analyzer): diagnostics

## Phase 2 — Daily driver

- [ ] Unified diagnostics panel, go to definition / references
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
