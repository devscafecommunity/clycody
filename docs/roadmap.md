# Roadmap

Scope discipline: no debugger, 3-way merge or git graph before the agent phase ships. (The
Markdown preview was pulled in early because the docs and agent output are Markdown.) Each item below is meant to land as one focused PR against `main` (see
[development.md](development.md) for the workflow and the quality gate).

## Phase 0: Scaffold ✅

Cargo workspace, crate boundaries, design docs, CI. (#1)

## Phase 1: Usable MVP ✅

- [x] `clycody-core`: rope buffer, versions, undo groups, save, cursor motions, edit ops, fold projection (#2)
- [x] `clycody-layout`: split tree, tabs, docks, hit-map, cua keymap, palette model + fuzzy ranking (#2)
- [x] `clycody-tui`: terminal guard, reader thread, frame-paced loop, keyboard + SGR mouse (#3/#4)
- [x] File explorer dock (files ignored by Git dimmed, or hidden with `files.hide_ignored`), fuzzy file palette, command palette, go to line (#3/#4)
- [x] tree-sitter highlighting (Rust, Python, JS/JSX, TS/TSX, JSON, TOML, Bash; incremental, visible range only) (#5)
- [x] LSP diagnostics (rust-analyzer and other stdio servers): gutter marks, underlines, problems panel, F8 navigation (#6)

## Phase 2: Daily driver

Suggested order. Earlier items unblock later ones.

1. ✅ **Config layering + hot reload**: see [config.md](config.md). Lives in `clycody-config`.
2. ✅ **Go to definition, references, hover, completion**: requests in `clycody-lsp/src/requests.rs`, UI in `clycody-tui/src/nav.rs` and `clycody-tui/src/completion.rs`.
   - Next: incremental `didChange` (ranges in the negotiated position encoding), signature help, and documentation for the selected suggestion (`completionItem/resolve`).
3. ✅ **Folding (AST + indent)**: regions from `Syntax::fold_ranges` or `clycody_core::fold::indent_regions`, per-view state in `clycody-tui/src/folding.rs`.
   - Next: fold comment and import groups, persist folds with the session (item 5).
4. **Full command palette**: add `@` document symbols (tree-sitter outline or LSP `documentSymbol`) to `clycody-layout/src/palette.rs::Mode`, with preview-on-highlight (transient tab).
5. **Session snapshot + WAL recovery**: design in [session-recovery.md](session-recovery.md). Persist layout and tabs to `session.toml`, write the per-doc WAL, and show the restore banner.
6. **`vim-lite` preset**: Normal/Insert/Visual modes in the editor input handler (`clycody-tui/src/editor.rs`); same layout/agent chords as `cua`.

Also planned for Phase 2:

- [x] Unified diagnostics panel (#6)
- [x] Servers for 20 groups of languages, with alternatives and install commands (`clycody-lsp/src/servers.rs`); 12 more grammars
- [x] Linters beside the language server: Clippy, Staticcheck, Ruff, Oxlint, Biome, ESLint, or your own (`clycody-lsp/src/linters.rs`, `[lint.*]`)
- [ ] Quick fixes from servers and linters (`textDocument/codeAction`), format on save
- [x] Go to definition / references, hover, go back (`Alt+-`)
- [x] Completion: popup while typing or with `Ctrl+Space`, fuzzy filtering, server trigger characters, auto-imports (`additionalTextEdits`), `editor.auto_complete`
- [x] Indentation guides, brackets coloured by depth, the pair at the cursor, brackets without a pair marked, indentation detected per file (`clycody-core/src/bracket.rs`, `indent.rs`, `clycody-tui/src/structure.rs`)
- [x] Format Document, with the tool each language is known for or its server; on save if asked to (`clycody-tui/src/format.rs`)
- [x] Suggestions without a language server: words of the open files and keywords (`clycody-tui/src/words.rs`)
- [x] Brackets, quotes and tags close while typing; Enter and closing brackets indent (`clycody-core/src/pairs.rs`, `clycody-tui/src/autoclose.rs`)
- [x] Folding: syntax tree (indentation fallback), gutter markers, `Alt+Z`, fold/unfold all, `editor.fold_mode`
- [x] Config layering + hot reload, keymap overrides
- [x] Settings window: every setting and shortcut, searchable, edited in place with keys or mouse, saved to the TOML files keeping comments (`clycody-config/src/registry.rs`, `clycody-tui/src/settings_ui.rs`)
- [x] Colour themes: JSON files with inheritance, palettes and dotted-token fallback, 17 built-in (incl. 8 colour-vision themes), live reload, settings preview (`clycody-theme`, `docs/themes.md`)
- [x] File icons in the explorer, tabs and file palette; Nerd Font or Unicode, part of themes (`clycody-theme/src/icons.rs`)
- [x] Minimap (braille, in syntax colours) and scrollbars to drag: editor and preview (both axes), explorer, lists; matches and problems marked (`clycody-tui/src/bars.rs`)
- [ ] Full command palette (`>`, `@`, `:`)
- [ ] Session snapshot + WAL recovery
- [ ] `vim-lite` preset
- [x] Markdown preview: beside (`Alt+V`, follows the editor) or in place, `--read` reader mode, clickable links, buttons to copy each block of code and to run shell code (`clycody-tui/src/markdown.rs`, `preview.rs`)
- [x] Command center (`Ctrl+T` `G`): tabs, commands, settings, themes and files in one window, with a column of quick actions (`clycody-tui/src/center.rs`, `quick.rs`)
- [x] Tunnels tab: servers of the SSH configuration, terminals on them, forwarded ports, a quick action, and the connection on the status bar (`clycody-ssh`, `clycody-tui/src/tunnels.rs`)
- [x] Docker tab: containers by Compose project, images, volumes; start, stop, restart, remove, logs, shell, compose up (`clycody-docker`, `clycody-tui/src/docker_ui.rs`)
- [x] Databases tab: MySQL, MariaDB, PostgreSQL, SQLite; tables, rows, changing values, queries (`clycody-db`, `clycody-tui/src/db_ui.rs`)
- [x] Reload the active tab (magic key, `L`): files from disk, programs from the start, lists again (`clycody-tui/src/reload.rs`)
- [x] Auto save (`files.auto_save`): half a second after the last key, never over a file changed from outside (`clycody-tui/src/autosave.rs`)
- [x] SQL editor in the Databases tab, and colours for `.sql` files (`clycody-tui/src/db_ui.rs`)
- [x] Tab strips that do not fit scroll with arrows and the wheel (`clycody-layout/src/frame.rs`)
- [x] Files made or removed by other programs appear in the explorer and in `Ctrl+P` (`clycody-tui/src/watch.rs`)
- [ ] Open and edit the files of a server
- [x] Magic key (`Ctrl+T`): move the active tab with the arrows, previewing where it lands; close, full screen, swap, resize (`clycody-tui/src/magic.rs`)
- [x] Move tabs between groups (drag and drop, `Ctrl+Alt+Arrows`), reorder tabs, resize splits and docks from the keyboard (`Alt+Shift+Arrows`) (`clycody-tui/src/arrange.rs`)
- [x] New file / folder, rename or move, move to trash, from the explorer and the palette (`clycody-tui/src/files.rs`)
- [x] Find / replace in file (`Ctrl+F` / `Ctrl+H`, regex, case, whole word) (`clycody-tui/src/find.rs`)
- [x] Search tab: the whole workspace as you type, results by file, files to include and leave out (`clycody-tui/src/search.rs`, `search_ui.rs`)
- [x] Integrated terminals (PTY), each a tab like any other, status-bar quick buttons (`clycody-term`, `clycody-tui/src/sessions.rs`)
- [ ] Multiple cursors (`Ctrl+D`, `Alt+Click`)
- [x] Git tab: changed files, diffs, stage / unstage, commit; branch and number of changes on the status bar (`clycody-git`, `clycody-tui/src/git_ui.rs`)
- [ ] Git gutter (added/modified/deleted lines)

## Phase 3: Native agents

Design in [protocol-agent.md](protocol-agent.md) and [cli-lifecycle.md](cli-lifecycle.md).

- [ ] Workspace trust store (needed before project configs can enable agent drivers, set LSP commands or override keys)
- [x] Agent-neutral interface: profiles, commands and events (`clycody-agent/src/driver.rs`)
- [ ] ACP driver (opencode, Gemini, Copilot, and Claude Code / Codex through adapters)
- [x] Agents tab: launcher for agent CLIs, each run in its own terminal tab (the terminal transport, without hunk review yet)
- [ ] Agent profiles in the config
- [ ] Context manifest + redaction (deny globs, byte budgets)
- [ ] Hunk review UI (Ready / Shifted / Conflicted), single undo group per pass (`EditSource::AgentJob` already exists in `clycody-core`)
- [ ] Command sandbox, approval policies, audit ledger

## Known limitations and tech debt

| Area | Today | Fix |
|---|---|---|
| Brackets | files over 2,000 lines are searched again only after a pause in typing, so a new bracket gets its colour 0.3 s later; of several unclosed ones the outermost is marked; C code with `#if` alternatives can show a wrong mark; no colours without a grammar | update only around the edit; prefer the one whose indentation does not fit |
| Closing tags | no JSX fragments (`<>`); renaming a tag does not rename its other half; Enter goes deeper after brackets, tags and Python or YAML `:`, not after `then`, `do` or `def` | linked editing; indentation queries |
| Formatting | whole files only; the tools come from `PATH`, not from `node_modules` or a virtual environment; no setting for another program | format the selection; `[format.<language>] command` |
| Undo/redo + tree-sitter | full re-parse after undo/redo (79 ms on a 9k-line file) | expose undo/redo edits from `DocumentBuffer` and feed them to `Syntax::edit` |
| Parsing broken code | with a syntax error above thousands of small top-level items, tree-sitter needs 0.1 to 0.2 s per 1000 lines on each key, on the UI thread (valid code: under 10 ms) | parse on a worker with a time limit, keep the old tree meanwhile |
| Sliders | none for terminals or the settings window; positions count folded lines; the minimap needs a font with braille | expose the scrollback length; map through folds |
| LSP sync | full text on every debounced change (120 ms) | incremental sync (Phase 2 item 2) |
| Folding | undo/redo that changes the line count unfolds the document (undo does not report where lines moved); runs of line comments and imports do not fold | expose undo edits (see the first row) |
| Search | no replace across files; the first 5000 results only; files over 4 MB are skipped; results do not follow later edits until `Enter` searches again | replace preview |
| Terminal | no find in the terminal; selection is lost when the program redraws past it; no shell setting (uses `$SHELL`); Windows untested | `terminal.shell` setting, search |
| Tunnels | they end with the editor and do not reconnect by themselves; remote files only through a terminal; a question of `ssh` is recognised by its last line ending in `:` or `?`; `Include` takes `*` only in file names | reconnect; remote files over SFTP |
| Databases | only on this machine or through a tunnel, as connections are not encrypted; the SQL editor is one for all connections, its text is lost when clycody closes, and a running query cannot be stopped; columns are suggested only for the table on screen; in PostgreSQL, only the database in the address is listed, not the others of the server; no adding rows or changing tables except with SQL; no filter or sorting | run SQL from a `.sql` file; TLS |
| Docker | no networks, no creating containers except through Compose, no memory and CPU figures | `docker stats` beside each container |
| Git | no push, pull, branch switching, discarding or staging of single hunks (use a terminal tab); one-line commit messages; diffs are cut at 512 KB; a commit that needs a passphrase typed in the terminal fails | add them to `clycody-git`; prompts through the UI |
| Markdown preview | re-renders the whole document on each change (fine for docs, slow for huge files); no images, math is shown as code, HTML as raw text; no Markdown highlighting in the editor (no grammar compiled in) | incremental rendering; a markdown tree-sitter grammar |
| Completion | snippets are inserted as plain text (placeholders dropped, no tab stops); no documentation side panel; commit characters ignored | snippet sessions; `completionItem/resolve` |
| Languages | no grammar for SCSS, Less, Markdown, Dockerfile and Svelte (plain text, with their server); code embedded in HTML and PHP is not highlighted; the grammars add 14 MB to the binary | injections; optional features in packages |
| Linters | only those with a language server; Biome and ESLint are recognised by their configuration in the workspace root, checked once per run; no quick fixes yet | run command-line linters; code actions |
| LSP servers | `[lsp.*]` and `[lint.*]` changes need a restart | restart the affected server and re-open its documents |
| Multiple views of one doc | other views' cursors shift with each edit, but their scroll does not | map scroll anchors through edits |
| Workspace search | also reads dependencies and build output (last), which takes a while in big projects; `files.hide_ignored` or `!vendor` in *Files* skips them | do not walk folders left out |
| Explorer | files made by other programs show within about half a second in open folders, and in `Ctrl+P` when it opens; language servers are not told about renames (`workspace/willRenameFiles`), so imports are not updated | the LSP request |
| Column math | goal column is counted in chars, not display cells (drifts on up/down across tabs and wide chars) | track the goal in display columns |
| `Ctrl+Shift+…` chords | need the kitty keyboard protocol | keep non-shift fallbacks (F1, palette) for every action |
| Async | the event loop uses threads + crossbeam; tokio only lives inside `LspManager` | fine for now; revisit when agents need streaming |
| Workspace trust / sessions | not implemented; project configs only get a safe subset | Phase 2/3 |
| rust-analyzer via rustup | the rustup proxy fails if the component is missing in the *default* toolchain (the repo pins `stable`) | `rustup component add rust-analyzer` for the default toolchain; clycody now shows the server's stderr when it dies |

## Conventions

- `main` is the only long-lived branch; every PR targets `main` directly (no stacked bases).
- Every PR runs the gate (`cargo fmt --check`, clippy `-D warnings`, tests) and updates this file plus the README keys table when behaviour changes.
