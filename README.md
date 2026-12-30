# clycody

**CLI code IDE** — a modern, batteries-included TUI editor in Rust: tabs, tiling splits and docks,
keyboard *and* mouse, LSP + tree-sitter, and native local coding agents — without plugin sprawl
and without Vim's modal learning curve on day one.

> Status: **Phase 1 in progress** — a working editor: explorer, tabs, splits, palette, mouse,
> undo/redo, save, tree-sitter highlighting. LSP diagnostics are next (see the [roadmap](docs/roadmap.md)).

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

## Build & run

```sh
cargo build --release
./target/release/clycody            # current folder
./target/release/clycody src/main.rs
cargo test --workspace
```

## Syntax highlighting

tree-sitter grammars compiled in by default: Rust, Python, JavaScript/JSX, TypeScript/TSX, JSON,
TOML, Bash. Each is a Cargo feature of `clycody-syntax` (`lang-rust`, `lang-python`, …), so a
minimal build can drop them. Parsing is incremental on edits and only the visible lines are
highlighted each frame.

## Keys (default `cua` preset)

| Keys | Action |
|---|---|
| `Ctrl+P` | Go to file (fuzzy) |
| `Ctrl+Shift+P` / `F1` | Command palette (`>`), shows every binding |
| `Ctrl+G` | Go to line (`:line[:col]`) |
| `Ctrl+S` / `Ctrl+Alt+S` | Save / save all |
| `Ctrl+B` / `Ctrl+J` | Toggle explorer / bottom panel |
| `Ctrl+Shift+E` / `Ctrl+E` | Focus explorer / editor |
| `Ctrl+\` (or `Alt+Shift+D`) / `Alt+Shift+H` | Split right / down |
| `Alt+Arrows` | Move focus between panes (left of the first pane = explorer) |
| `Ctrl+W`, `Ctrl+PgUp/PgDn` | Close tab, previous/next tab |
| `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | Undo / redo (typing is grouped per word) |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut (whole line without a selection) / paste — also sets the system clipboard via OSC 52 |
| `Ctrl+A`, `Ctrl+Shift+K` | Select all, delete line |
| `Ctrl+Q` | Quit (asks again if there are unsaved files) |

Mouse: click tabs (middle-click or `×` closes), drag split dividers and dock borders, click to place
the cursor, double/triple-click selects word/line, drag or Shift+click to select, wheel scrolls.

`Ctrl+Shift+…` chords need a terminal with the kitty keyboard protocol (kitty, WezTerm, Ghostty,
foot, recent Alacritty); everything also has a fallback (`F1`, palette). Set
`CLYCODY_NO_KITTY_KEYS=1` to disable the protocol.

## License

MIT — see [LICENSE](LICENSE).
