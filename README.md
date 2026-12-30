# clycody

**CLI code IDE** — a modern, batteries-included TUI editor in Rust: tabs, tiling splits and docks,
keyboard *and* mouse, LSP + tree-sitter, and native local coding agents — without plugin sprawl
and without Vim's modal learning curve on day one.

> Status: **scaffold**. The workspace layout and design docs are in place; no editor logic yet.

## Goals

- **Zero plugin sprawl** — file explorer, tabs, splits, LSP, fuzzy finder and agent pane ship in the box.
- **Keyboard + mouse hybrid** — click tabs, drag dividers, fold from the gutter; VS Code-like (`cua`) default keymap, optional `vim-lite`.
- **Local agents as first-class panes** — agents *propose* (patches, commands); clycody reviews hunks and sandboxes commands.
- **Light enough for SSH, containers and low-RAM laptops** — single static binary.

## Non-goals (for now)

Graphical debugger, Markdown preview, 3-way merge, git graph, extension marketplace, embedded scripting.

## Workspace

| Crate | Responsibility |
|---|---|
| `clycody-core` | Buffers, `DocVersion`, undo groups, patch/hunk engine, folding projection (pure Rust) |
| `clycody-syntax` | tree-sitter parses, highlights, fold regions, outlines |
| `clycody-layout` | Binary tiling tree, tabs, docks, hit-testing, keymaps |
| `clycody-lsp` | Async LSP client, debounced `didChange`, versioned diagnostics |
| `clycody-agent` | Agent drivers, context manifest, redaction, command sandbox |
| `clycody-tui` | ratatui + crossterm frontend, frame-paced UI loop |
| `clycody-cli` | `clycody` binary: flags, config, trust, runtime wiring, shutdown |

## Docs

- [Architecture & event loop](docs/architecture.md)
- [Data model](docs/data-model.md)
- [Keymaps, layout & command palette](docs/keymaps.md)
- [Agent protocol](docs/protocol-agent.md)
- [Configuration](docs/config.md)
- [CLI lifecycle, trust & shutdown](docs/cli-lifecycle.md)
- [Sessions & crash recovery](docs/session-recovery.md)
- [Roadmap](docs/roadmap.md)

## Build

```sh
cargo build
cargo test --workspace
cargo run -p clycody-cli -- .
```

## License

MIT — see [LICENSE](LICENSE).
