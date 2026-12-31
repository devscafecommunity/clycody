# clycody

**CLI code IDE** — a modern, batteries-included TUI editor in Rust: tabs, tiling splits and docks,
keyboard *and* mouse, LSP + tree-sitter, and native local coding agents — without plugin sprawl
and without Vim's modal learning curve on day one.

> Status: **Phase 1 complete** — a working editor: explorer, tabs, splits, palette, mouse,
> undo/redo, save, tree-sitter highlighting and LSP diagnostics. Phase 2 (daily driver) is next —
> see the [roadmap](docs/roadmap.md).

## Goals

- **Zero plugin sprawl** — file explorer, tabs, splits, LSP, fuzzy finder and agent pane ship in the box.
- **Keyboard + mouse hybrid** — click tabs, drag dividers, fold from the gutter; VS Code-like (`cua`) default keymap, optional `vim-lite`.
- **Bring your own agent** — one interface for any CLI agent (Claude Code, opencode, Codex, …; planned); agents *propose* (patches, commands); clycody reviews hunks and sandboxes commands, and it isnt bloated to the core on the editor.
- **Light enough for SSH, containers and low-RAM laptops** — single static binary.

## Non-goals (for now)

Graphical debugger, 3-way merge, git graph, extension marketplace, embedded scripting.

## Workspace

| Crate | Responsibility |
|---|---|
| `clycody-core` | Buffers, `DocVersion`, undo groups, patch/hunk engine, folding projection (pure Rust) |
| `clycody-syntax` | tree-sitter parses, highlights, fold regions, outlines |
| `clycody-layout` | Binary tiling tree, tabs, docks, hit-testing, keymaps |
| `clycody-lsp` | Async LSP client, debounced `didChange`, versioned diagnostics |
| `clycody-config` | Layered TOML settings, validation, change detection |
| `clycody-agent` | Agent drivers, context manifest, redaction, command sandbox |
| `clycody-term` | Integrated terminal: programs on PTYs and a terminal emulator |
| `clycody-theme` | Theme files: parsing, inheritance, token lookup; the built-in themes |
| `clycody-tui` | ratatui + crossterm frontend, frame-paced UI loop |
| `clycody-cli` | `clycody` binary: flags, trust, runtime wiring, shutdown |

## Docs

- [Architecture & event loop](docs/architecture.md)
- [Data model](docs/data-model.md)
- [Keymaps, layout & command palette](docs/keymaps.md)
- [Agent protocol](docs/protocol-agent.md)
- [Configuration](docs/config.md)
- [CLI lifecycle, trust & shutdown](docs/cli-lifecycle.md)
- [Sessions & crash recovery](docs/session-recovery.md)
- [Roadmap](docs/roadmap.md) — next steps, known limitations
- [Development guide](docs/development.md) — workflow, quality gate, testing, pitfalls

## Install & update

Linux and macOS. Needs `git`, a Rust toolchain ([rustup](https://rustup.rs)) and a C compiler (the
tree-sitter grammars are C). The script builds from source and installs `clycody` to
`~/.local/bin`, plus the short alias **`cly`** (`cly .`, `cly src/main.rs`):

```sh
curl -fsSL https://raw.githubusercontent.com/devscafecommunity/clycody/main/scripts/install.sh | sh
```

Running it again updates to the latest `main` (it does nothing if you are up to date):

```sh
curl -fsSL https://raw.githubusercontent.com/devscafecommunity/clycody/main/scripts/install.sh | sh -s -- --update
# or, without downloading the script again:
sh ~/.local/share/clycody/src/scripts/install.sh --update
```

| Option | Effect |
|---|---|
| `--check` | Only report whether an update is available |
| `--ref <branch\|tag\|commit>` | Build a specific version (default `main`) |
| `--prefix <dir>` | Install into `<dir>/bin` (default `~/.local`) |
| `--force` | Rebuild even if up to date |
| `--uninstall` | Remove the binary and the cached sources (keeps `~/.config/clycody`) |

The sources are kept in `~/.local/share/clycody/src`, so updates rebuild incrementally. On Windows,
use `cargo install --git https://github.com/devscafecommunity/clycody clycody-cli --locked` (add
`--force` to update); with `cargo install` the alias is up to you (for example
`ln -s clycody ~/.cargo/bin/cly`).

## Build & run from a checkout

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

## Markdown preview

`.md` files render in the terminal: headings, emphasis, lists and task lists, tables, code blocks
with syntax highlighting, quotes and GitHub alerts (`> [!NOTE]`), links and footnotes.

- `Alt+V` opens the preview beside the editor (again to close it). It updates as you type and follows
  the editor's scroll.
- `Alt+Shift+V` swaps the editor for the preview in the same pane, and back.
- `cly --read README.md` (or `-r`) opens just the rendered document, full width.
- Select text by dragging (double-click: word, triple-click: line, `Ctrl+A`: all) and copy it with
  `Ctrl+C`; `Esc` clears the selection.
- In the preview, `↑`/`↓`, `PgUp`/`PgDn`, `Space`, `Home`/`End` and the wheel scroll. Click a link:
  `#anchors` jump to the heading, relative files open, URLs open in the browser (or are copied).

## Terminal and agents

The bottom panel has a **TERMINAL** and an **AGENTS** tab, and the status bar has quick buttons for
them, as in VS Code: `✖ 0 ⚠ 0` (problems), `⌨ Terminal` and `✦ Agents`. Click one to open its panel,
click it again to close it.

- **Terminal:** your shell (`$SHELL`) in the workspace folder, with colours, full-screen programs
  (`less`, `vim`, `htop`), mouse support for programs that ask for it, and 5000 lines of history
  (wheel to scroll). Several terminals show as chips in the panel header (`name ×`, `+`).
- **Agents:** a launcher lists the agent CLIs clycody knows (Claude Code, Codex, Gemini CLI, GitHub
  Copilot CLI, opencode, Aider, Hermes) and whether each is installed. Pick one to run it in the
  panel, in the workspace folder. Several can run at once; `+ agent` goes back to the launcher.
- While a terminal has focus every key goes to the program, except: ``Ctrl+` ``/`Alt+T`, `Alt+A`,
  `Ctrl+Shift+C`/`V`, `Ctrl+Shift+P`, `Ctrl+P`, `Ctrl+J`, `Alt+↑` (back to the editor),
  `Alt+Shift+↑/↓` (panel height), `Ctrl+,` and `Ctrl+Q`.
- Select text by dragging; `Ctrl+C` copies when something is selected (otherwise it interrupts the
  program, as usual). A finished program says so; `Enter` closes it.

## Themes

17 colour themes ship with clycody: `dark` (default, keeps your terminal's colours), `light`,
`dracula`, `cyberpunk`, `flashbang` (light, high contrast), `nightsqueeze` (dark, high contrast),
`midnight` (dim, for dark rooms), `hacking`, `prismarine`, and eight for colour-vision
deficiencies (deuteranomaly, deuteranopia, protanomaly, protanopia, tritanomaly, tritanopia,
monochromacy, achromatopsia).

Pick one in the settings window (*Appearance → Color Theme*, `←`/`→` preview live) or with
`theme = "dracula"` under `[appearance]`. A theme is a single JSON file you can share: put it in
`~/.config/clycody/themes/`, inherit any other theme with `"extends"`, and override only what you
want. *Preferences: New Color Theme from Current* starts one for you, and saved changes show at
once. Format, tokens and the reasoning behind the colour-vision themes:
[docs/themes.md](docs/themes.md).

## Language servers

clycody starts a server the first time you open a file of its language (one per language, JS and
TS share one) and shows its diagnostics as gutter dots, underlines, status-bar counts and in the
problems panel (`Ctrl+J`; click a row to jump, `F8`/`Shift+F8` to walk them).

| Language | Server (must be on `PATH`) |
|---|---|
| Rust | `rust-analyzer` (`rustup component add rust-analyzer`) |
| Python | `pyright-langserver --stdio` |
| JS / TS / JSX / TSX | `typescript-language-server --stdio` |
| JSON | `vscode-json-language-server --stdio` |
| TOML | `taplo lsp stdio` |
| Bash | `bash-language-server start` |

A missing server is reported once in the status bar; a server that dies during startup shows the
last lines of its stderr. `CLYCODY_NO_LSP=1` disables servers, `CLYCODY_LSP_LOG=<file>` logs every
server event.

## Configuration

**Settings window: `Ctrl+,` or `F10`** (or *Preferences: Open Settings* in the palette). Every
setting and shortcut is in one list:
- type to search; `Tab` switches section (All, Modified, Editor, Layout, Languages, Shortcuts);
- `Enter`/`Space` toggles a switch or edits a value, `←`/`→` adjust numbers and choices;
- `Del` resets to the default; on a shortcut, `Enter` then the new keys;
- `F2` switches between your user settings and this workspace's settings;
- each row shows its value, `●` if you changed it, and below it what it does and where the value comes from.

The mouse works too: click a section, a row, or a value to change it. Changes are saved at once, to
the TOML file below (comments kept), which you can also edit by hand
(*Preferences: Open User Settings File*).

Settings live in `~/.config/clycody/config.toml` and are reloaded when you save the file:

```toml
[editor]
tab_size = 2

[[keymap.overrides]]
scope = "global"
chord = "f5"
action = "dock.toggle_bottom"
```

A repository can set editor and layout options in `.clycody/config.toml`, but not commands or keys.
`--set editor.tab_size=2` overrides a setting for one run and `--config FILE` replaces the user file.
All settings: [docs/config.md](docs/config.md).

## Keys (default `cua` preset)

| Keys | Action |
|---|---|
| `Ctrl+P` | Go to file (fuzzy) |
| `Ctrl+Shift+P` / `F1` | Command palette (`>`), shows every binding |
| `Ctrl+,` / `F10` | Settings window (settings and shortcuts) |
| `Ctrl+G` | Go to line (`:line[:col]`) |
| `Ctrl+S` / `Ctrl+Alt+S` | Save / save all |
| `Ctrl+B` / `Ctrl+J` | Toggle explorer / bottom panel |
| ``Ctrl+` `` / `Alt+T` | Toggle the terminal (starts a shell the first time) |
| ``Ctrl+Shift+` `` / `Alt+Shift+T` | New terminal |
| `Alt+A` | Toggle the agents panel |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy the terminal selection / paste into the terminal |
| `Ctrl+Shift+E` / `Ctrl+E` | Focus explorer / editor |
| `Ctrl+\` (or `Alt+Shift+D`) / `Alt+Shift+H` | Split right / down |
| `Alt+Arrows` | Move focus between panes (left of the first pane = explorer, below the last = bottom panel) |
| `Ctrl+Alt+Arrows` | Move the tab to the group on that side (a new group if there is none) |
| `Ctrl+Shift+PgUp` / `Ctrl+Shift+PgDn` | Move the tab left / right within its group |
| `Alt+Shift+Arrows` | Move the nearest border that way (split divider, or the explorer / bottom panel edge); *Equalize Split Sizes* in the palette resets |
| `Ctrl+W`, `Ctrl+PgUp/PgDn` | Close tab, previous/next tab |
| `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | Undo / redo (typing is grouped per word) |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut (whole line without a selection) / paste — also sets the system clipboard via OSC 52 |
| `Ctrl+A`, `Ctrl+Shift+K` | Select all, delete line |
| `F8` / `Shift+F8` | Next / previous problem |
| `F12` (or `Ctrl+click`) / `Shift+F12` | Go to definition / find all references (needs a language server) |
| `Alt+I` | Type and documentation at the cursor (`PgUp`/`PgDn` scroll, `Esc` closes) |
| `Alt+-` | Go back to where the last jump started |
| `Alt+Z` (or `Ctrl+Shift+[`), click `▾`/`▸` in the gutter | Fold / unfold the block at the cursor |
| `Alt+Shift+F` / `Alt+Shift+U` | Fold all / unfold all |
| `Alt+V` / `Alt+Shift+V` | Markdown preview beside / in place |
| `Ctrl+Space` | Suggestions (they also open while typing; `↑`/`↓` pick, `Enter`/`Tab` insert, `Esc` closes) |
| `Ctrl+Shift+M` | Show and focus the problems panel (arrows, `Enter`; `Esc` returns to the editor) |
| `Ctrl+Q` | Quit (asks again if there are unsaved files) |

Mouse: click tabs (middle-click or `×` closes); drag a tab to another group's tab strip, to the
middle of a group (joins it) or to an edge of one (new group on that side; `Esc` cancels); drag
split dividers and dock borders (highlighted while dragged), click to place
the cursor, double/triple-click selects word/line, drag or Shift+click to select, wheel scrolls.

`Ctrl+Shift+…` chords need a terminal with the kitty keyboard protocol (kitty, WezTerm, Ghostty,
foot, recent Alacritty); everything also has a fallback (`F1`, palette). Set
`CLYCODY_NO_KITTY_KEYS=1` to disable the protocol.

## License

MIT — see [LICENSE](LICENSE).
