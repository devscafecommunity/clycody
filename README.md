<div align="center">

<h1>clycody</h1>

<p><b>A modern code editor that lives in your terminal.</b><br>
Tabs, tiling splits, mouse and keyboard, language servers, an integrated terminal and your coding
agents, in one fast binary, with no plugins to assemble and no modal editing to learn on day one.</p>

<p>
<a href="https://github.com/devscafecommunity/clycody/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/devscafecommunity/clycody/actions/workflows/ci.yml/badge.svg"></a>
<img alt="Rust 2024" src="https://img.shields.io/badge/rust-2024_edition-orange?logo=rust">
<img alt="Linux and macOS" src="https://img.shields.io/badge/platform-linux%20%7C%20macOS-informational">
<a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

<p>
<a href="#install">Install</a> ·
<a href="#features">Features</a> ·
<a href="#keys">Keys</a> ·
<a href="docs/themes.md">Themes</a> ·
<a href="docs/config.md">Configuration</a> ·
<a href="docs/roadmap.md">Roadmap</a>
</p>

<img src="docs/assets/hero.png" alt="clycody with the explorer, a Rust file, the rendered README beside it and a terminal tab below it, in the Dracula theme" width="100%">

</div>

## Why

Terminal editors are fast and work everywhere, but most ask you to learn a modal language first
and then build your own IDE out of plugins. Desktop IDEs are easy to start with, but heavy, and
their extension lists are harder to clean up than to replace. clycody sits in between:

- **Batteries included.** Explorer, tabs, splits, fuzzy finder, language servers, terminal,
  Markdown preview, themes and an agents panel ship in the box.
- **Keyboard *and* mouse.** VS Code-style shortcuts (`cua`), clickable tabs, draggable dividers,
  folding from the gutter. Nothing to memorize before you can type.
- **Bring your own agent.** Claude Code, Codex, Gemini CLI, opencode and others run beside your
  code in their own tab, so the editor core stays small instead of bloating around one agent.
- **Light.** One binary, no runtime, comfortable over SSH, in containers and on small laptops.

> [!NOTE]
> **Status:** Phase 1 (a working editor) is done and Phase 2 (daily driver) is well under way.
> See the [roadmap](docs/roadmap.md) for what comes next and the known limitations.

## Install

Linux and macOS. Needs `git`, a Rust toolchain ([rustup](https://rustup.rs)) and a C compiler (the
tree-sitter grammars are C):

```sh
curl -fsSL https://raw.githubusercontent.com/devscafecommunity/clycody/main/scripts/install.sh | sh
```

This builds from source and installs `clycody` to `~/.local/bin`, plus the short alias **`cly`**:

```sh
cly .                 # open the current folder
cly src/main.rs       # open a file
cly --read README.md  # read a Markdown file, rendered
```

Run the same command again to update (it does nothing when you are up to date).

<details>
<summary>Installer options, updating, Windows, building from a checkout</summary>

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

The sources are kept in `~/.local/share/clycody/src`, so updates rebuild incrementally.

**Windows** (untested): `cargo install --git https://github.com/devscafecommunity/clycody clycody-cli --locked`
(add `--force` to update). With `cargo install` the `cly` alias is up to you, for example
`ln -s clycody ~/.cargo/bin/cly`.

**From a checkout:**

```sh
cargo build --release
./target/release/clycody            # current folder
./target/release/clycody src/main.rs
cargo test --workspace
```

</details>

## Features

<table>
<tr>
<td width="50%"><img src="docs/assets/lsp.png" alt="rust-analyzer diagnostics: a red gutter dot, an underlined call and the problems panel"></td>
<td width="50%">

### Language servers

Diagnostics as gutter dots, underlines, status-bar counts and a **problems panel**, plus
**completion**, **go to definition**, **find references**, **hover docs** and jumping back.

Servers start on demand for **20 groups of languages**, from Rust, Python, TypeScript and Go to YAML,
CSS and Dockerfiles, when you have them installed.

**Linters** run beside them and report to the same place: Clippy, Staticcheck, Ruff, Oxlint, Biome,
ESLint, or any other that speaks the language server protocol.

tree-sitter **highlighting** and **folding** for 20 languages, incremental as you type.

</td>
</tr>
<tr>
<td width="50%">

### Settings without the maze

One window (`Ctrl+,` / `F10`) for every setting **and** every shortcut. Type to search, `←`/`→`
to change a value, `Del` to reset, `F2` to switch between your settings and the workspace's.

Each row says what it does and where its value comes from. Changes apply at once and are saved
to a plain TOML file, comments kept.

</td>
<td width="50%"><img src="docs/assets/settings.png" alt="The settings window with the Appearance and Editor sections, in the Prismarine theme"></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/agents.png" alt="The agents tab beside a Rust file, listing Claude Code, opencode and Hermes as installed, in the Cyberpunk theme"></td>
<td width="50%">

### Terminal, agents and Git

A real **terminal**: colours, full-screen programs, mouse and history. Each one is a tab like any
other: drag it beside your code, split it, or keep several in one group.

The **agents** tab finds the coding agents you have installed and runs each one in its own tab,
in the workspace, next to your code.

The **Git** tab lists what changed, with the diff beside it: stage files, commit, and see the branch
on the status bar.

Quick buttons on the status bar open the problems, a terminal, the agents and Git.

</td>
</tr>
<tr>
<td width="50%">

### Markdown preview

`.md` files render in the terminal: headings, lists, task lists, tables, highlighted code,
GitHub alerts and links. Show the preview beside the source (`Alt+V`) and it follows your edits
and your scrolling, or read a document on its own with `cly --read`.
Text wraps; wide tables and code keep their width and scroll sideways.

Links work: anchors scroll, files open, URLs go to the browser. Text can be selected and copied,
and each block of code has a **Copy** button. Shell code has **Run** too: it runs in a terminal tab,
in the workspace folder, and stops at the first command that fails.

</td>
<td width="50%"><img src="docs/assets/markdown.png" alt="docs/themes.md beside its rendered preview, in the Light theme"></td>
</tr>
</table>

### Tunnels, databases and Docker

Each is a tab, opened from the command center (`Ctrl+T` `G`) or with its key.

- **Tunnels** lists the servers of your `~/.ssh/config`: open a terminal on one, or forward ports
  through it (`5432`, `8080:db:5432`, `socks 1080`, `remote 9000:3000`). While you are connected,
  the status bar says to where. It uses your `ssh`, keys and agent; passwords go straight to it.
- **Databases** opens MySQL, MariaDB, PostgreSQL and SQLite: browse the tables, change a value or
  delete a row, and run SQL. Passwords are asked for and never saved. Databases on other machines
  are reached through a tunnel.
- **Docker** lists containers by Compose project, images and volumes: start, stop, restart or remove
  them, follow a log, or open a shell in one.

### Auto save

Turn on *Auto Save* in the settings (`Ctrl+T` `G`, type `auto save`, `Enter`) and each file is saved
half a second after the last key: handy with hot reload. If something else changed the file
meanwhile, clycody says so instead of writing over it.

### Formatting

`Alt+Shift+I` lays the file out the way its language does it, with the settings your project already
has for the tool. The first one installed is used:

| Language | Formatter |
|---|---|
| PHP | the language server (`npm install -g intelephense`) |
| JavaScript, TypeScript, JSON, CSS | Prettier, Biome, or the language server |
| HTML, SCSS, Less, YAML, Markdown | Prettier, or the language server |
| Python | Ruff, Black, or the language server |
| Rust / Go / C and C++ | rust-analyzer or rustfmt / gofmt / clang-format |
| Shell / Lua / TOML | shfmt / StyLua / Taplo |
| Others | the language server, if it can |

*Format on Save* is in the settings, off by default. Prettier can run code from a project (plugins,
`prettier.config.js`), so clycody refuses those until you allow it in *Settings > Formatting*.

### Themes

17 colour themes, from your terminal's own colours to Dracula, Cyberpunk, high-contrast light and
dark, a dim theme for coding at night, and **eight themes for colour-vision deficiencies**
(deuteranomaly, deuteranopia, protanomaly, protanopia, tritanomaly, tritanopia, monochromacy,
achromatopsia), checked by simulation in the test suite.

A theme is **one JSON file you can share**. `extends` another theme and change only what you
want; saved changes show immediately. Format and tokens: [docs/themes.md](docs/themes.md).

**File icons** are part of themes too. With a [Nerd Font](https://www.nerdfonts.com) in your
terminal, set *Appearance → File Icons* to `nerd`; other fonts get plain symbols.

<img src="docs/assets/themes.png" alt="Nine themes side by side: dark, dracula, cyberpunk, flashbang, hacking, prismarine, midnight, nightsqueeze and colorblind-deuteranopia" width="100%">

### And the basics, done properly

- **Tiling splits and docks.** Split right or down, drag tabs between groups or to an edge to make
  a new one, resize with the mouse or `Alt+Shift+arrows`.
- **Fuzzy finder and command palette.** `Ctrl+P` for files, `Ctrl+Shift+P` for every command with
  its shortcut, `Ctrl+G` for a line.
- **Editing.** Undo grouped by word, clipboard through OSC 52 (works over SSH), whole-line
  cut/copy, mouse selection, folding.
- **Safe with untrusted repositories.** A project's `.clycody/config.toml` can set editor options
  and a theme, but never programs to run or key bindings.

## Keys

The default preset is VS Code-like (`cua`). Every command is also in the palette
(`Ctrl+Shift+P`), next to its shortcut.

| Keys | Action |
|---|---|
| `Ctrl+P` / `Ctrl+Shift+P` (`F1`) | Go to file / command palette |
| `Ctrl+,` (`F10`) | Settings and shortcuts |
| `Ctrl+S` / `Ctrl+W` / `Ctrl+Q` | Save / close tab / quit |
| `Ctrl+B` / `Ctrl+J` | Toggle explorer / bottom panel |
| `Ctrl+T` | **Magic key**: move the tab with the arrows, or `Space` next window, `X` close, `L` reload, `Z` full screen, `S` swap, `R` resize, `G` command center |
| ``Ctrl+` `` (`Alt+T`) / `Alt+A` | Toggle terminal / agents |
| `Ctrl+\` / `Alt+Shift+H` | Split right / down |
| `Alt+Arrows` / `Ctrl+Alt+Arrows` | Move focus / move the tab to the group on that side |
| `F12` / `Shift+F12` / `Alt+I` | Go to definition / references / hover |
| `Alt+Shift+I` (`Ctrl+Shift+I`) | Format the file with the tool of its language (see [Formatting](#formatting)) |
| `Alt+B` | Go to the matching bracket, or to the start of the block |
| `(` `[` `{` `"` `'` `<tag>` | The closing half comes by itself; typing it steps over it. With text selected, the pair goes around it. `</` closes the open tag. Off: *Close Brackets, Quotes and Tags* in the settings |
| `Ctrl+Space` / `F8` | Suggestions / next problem |
| `Alt+V` / `Alt+Shift+V` | Markdown preview beside / in place |

<details>
<summary>All keys and mouse actions</summary>

| Keys | Action |
|---|---|
| `Ctrl+P` | Go to file (fuzzy) |
| `Ctrl+Shift+P` / `F1` | Command palette (`>`), shows every binding |
| `Ctrl+,` / `F10` | Settings window (settings and shortcuts) |
| `Ctrl+G` | Go to line (`:line[:col]`) |
| `Ctrl+S` / `Ctrl+Alt+S` | Save / save all |
| `Ctrl+N` | New file; missing folders are created, and a name ending in `/` makes a folder |
| `F2` | Rename or move the active file, or the one selected in the explorer |
| `N` / `Shift+N` / `Del` in the explorer | New file / new folder / move to the trash (asks first) |
| `Ctrl+F` / `Ctrl+H` | Find / replace in the file: `Enter` or `↓` next, `↑` previous, `Tab` switches field, `Enter` in *Replace* replaces one, `Alt+Enter` all |
| `Alt+C` / `Alt+W` / `Alt+R` while searching | Match case / whole word / regular expression (`$1` in the replacement) |
| `F3` / `Shift+F3` | Next / previous match, also with the find bar closed |
| `Alt+F` (`Ctrl+Shift+F`) | Search tab: finds as you type in the whole workspace, by file. `Tab` goes to *Files* (`*.php, !vendor`) and to the results; there `Enter` opens, `←` / `→` fold a file |
| *Hide Files Ignored by Git* in the settings | Off by default: the explorer, `Ctrl+P` and the search show every file except `.git`; ignored ones are dimmed in the explorer |
| `Alt+M` | Show / hide the minimap (*Minimap* in the settings keeps the choice) |
| Drag or click a scrollbar or the minimap | Scroll; marks on the bar show matches and problems |
| `Ctrl+B` / `Ctrl+J` | Toggle explorer / bottom panel |
| `Ctrl+T` | Magic key, also in a terminal (twice sends `Ctrl+T` to the program): outlines the active tab. Arrows choose a side of the group or the next group, `Tab` / `Shift+Tab` the position among its tabs, `Enter` moves it, `Esc` cancels |
| Magic key, then `Space` | Focus the next window: the explorer, then each group. Hold `Ctrl+T` and keep pressing `Space` to go on |
| Magic key, then `L` | Reload the tab, as if closed and opened again: reads the file from disk, or starts the program again |
| Magic key, then `X` / `Z` | Close the tab / give it the whole screen and back |
| Magic key, then `S` | Swap two tabs: arrows or `Tab` choose the other one, in any group, `Enter` swaps |
| Magic key, then `G` | Command center: open tabs, all commands, settings, themes and files in one window. `Tab` next section, `Enter` runs or changes, `←` / `→` go to the quick actions (search, new terminal, agents) |
| Magic key, then `R` | Resize the group: arrows push its borders, `=` evens them out, `Enter` keeps, `Esc` undoes |
| ``Ctrl+` `` / `Alt+T` | Go to the terminal (starts a shell the first time) and back to the document |
| ``Ctrl+Shift+` `` / `Alt+Shift+T` | New terminal tab |
| `Alt+A` / `Alt+Shift+A` | Go to the agent and back / start another agent |
| `Alt+G` | Go to the Git tab and back |
| `Alt+U` | Go to the Tunnels tab and back |
| `Alt+D` | Go to the Docker tab and back |
| `Alt+S` | Go to the Databases tab and back |
| `Ctrl+Enter` / `F5` | In its SQL editor (`Q` or the Query button): run the statement at the cursor, or the selection |
| In the Git tab | `Space` stage / unstage the file or group, `A` stage all, `U` unstage all, `C` commit, `Enter` open the file, `PgUp`/`PgDn` scroll the diff, `R` refresh |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy the terminal selection / paste into the terminal |
| `Ctrl+Shift+E` / `Ctrl+E` | Focus explorer / editor |
| `Ctrl+\` (or `Alt+Shift+D`) / `Alt+Shift+H` | Split right / down |
| `Alt+Arrows` | Move focus between panes (left of the first pane = explorer, below the last = bottom panel) |
| `Ctrl+Alt+Arrows` | Move the tab to the group on that side (a new group if there is none) |
| `Ctrl+Shift+PgUp` / `Ctrl+Shift+PgDn` | Move the tab left / right within its group |
| `Alt+Shift+Arrows` | Move the nearest border that way (split divider, or the explorer / bottom panel edge); *Equalize Split Sizes* in the palette resets |
| `Ctrl+W` (`Alt+Shift+W`), `Ctrl+PgUp/PgDn` | Close tab, previous/next tab; in a terminal only `Alt+Shift+W` closes, since shells use `Ctrl+W` |
| `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | Undo / redo (typing is grouped per word) |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut (whole line without a selection) / paste; also sets the system clipboard via OSC 52 |
| `Ctrl+A`, `Ctrl+Shift+K` | Select all, delete line |
| `F8` / `Shift+F8` | Next / previous problem |
| `F12` (or `Ctrl+click`) / `Shift+F12` | Go to definition / find all references (needs a language server) |
| `Alt+I` | Type and documentation at the cursor (`PgUp`/`PgDn` scroll, `Esc` closes) |
| `Alt+-` | Go back to where the last jump started |
| `Alt+Z` (or `Ctrl+Shift+[`), click `▾`/`▸` in the gutter | Fold / unfold the block at the cursor |
| `Alt+Shift+F` / `Alt+Shift+U` | Fold all / unfold all |
| `Alt+V` / `Alt+Shift+V` | Markdown preview beside (follows the editor) / in place |
| `Ctrl+Space` | Suggestions (they also open while typing; `↑`/`↓` pick, `Enter`/`Tab` insert, `Esc` closes). Without a language server: words of the open files and keywords, where `Enter` inserts only after picking with the arrows |
| `Ctrl+Shift+M` | Show and focus the problems panel (arrows, `Enter`; `Esc` returns to the editor) |
| `Ctrl+Q` | Quit (asks again if there are unsaved files) |

**Mouse:** click tabs (middle-click or `×` closes); when they do not fit, `‹` `›` or the wheel over them scrolls; drag a tab to another group's tab strip, to
the middle of a group (joins it) or to an edge of one (new group on that side; `Esc` cancels);
drag split dividers and dock borders; click to place the cursor, double/triple-click selects a
word/line, drag or `Shift+click` to select, wheel scrolls (with `Shift`, sideways). Status-bar buttons go to
the problems, terminal, agent or Git, and back. In the Git tab, click a checkbox to stage and
double-click a file to open it. In the Markdown preview and the terminal, drag to select and `Ctrl+C` copies.

**Terminals and agents are tabs**: move, split, reorder and close them with the same keys and
mouse actions as files. A new terminal opens below the document and a new agent on its right when
there is room. Splitting a terminal starts another one, and closing a working agent asks twice.

**While a terminal has focus** every key goes to the program, except the chords above for tabs,
groups and borders with arrows, `PgUp`/`PgDn` or `Shift`, ``Ctrl+` ``/`Alt+T`, `Alt+A`, `Alt+G`, `Alt+U`, `Alt+D`, `Alt+S`,
`Ctrl+Shift+C`/`V`, `Ctrl+Shift+P`, `Ctrl+P`, `Ctrl+,` and `Ctrl+Q`. `Ctrl+C` copies when text is
selected and interrupts the program otherwise.

`Ctrl+Shift+…` and ``Ctrl+` `` need a terminal with the kitty keyboard protocol (kitty, WezTerm,
Ghostty, foot, recent Alacritty); everything also has a fallback (`F1`, `F10`, `Alt+T`, the
palette). Set `CLYCODY_NO_KITTY_KEYS=1` to disable the protocol.

</details>

## Configuration

Use the settings window, or edit `~/.config/clycody/config.toml` (reloaded when you save it):

```toml
[editor]
tab_size = 2

[appearance]
theme = "dracula"

[[keymap.overrides]]
scope = "global"
chord = "f5"
action = "dock.toggle_bottom"
```

A repository can set editor, layout and theme options in `.clycody/config.toml`, but not commands
or keys. `--set editor.tab_size=2` overrides a setting for one run, and `--config FILE` replaces
the user file. Every setting: [docs/config.md](docs/config.md).

<details>
<summary>Language servers and grammars</summary>

clycody starts a server found on your `PATH` the first time you open a file of its language.

| Language | Server, in order of preference | To install the first |
|---|---|---|
| Rust | `rust-analyzer` | `rustup component add rust-analyzer` |
| Python | `pyright-langserver`, `basedpyright-langserver`, `pylsp`, `jedi-language-server` | `npm install -g pyright` |
| JS / TS / JSX / TSX | `typescript-language-server`, `vtsls`, `tsc --lsp` (TypeScript 7) | `npm install -g typescript-language-server typescript` |
| JSON, HTML, CSS / SCSS / Less | `vscode-json-language-server`, `vscode-html-language-server`, `vscode-css-language-server` | `npm install -g vscode-langservers-extracted` |
| TOML | `taplo`, `tombi` | `cargo install taplo-cli --locked --features lsp` |
| Shell | `bash-language-server` | `npm install -g bash-language-server` |
| Go | `gopls` | `go install golang.org/x/tools/gopls@latest` |
| C / C++ | `clangd` | your system's package |
| Java | `jdtls` | your system's package |
| C# | `csharp-ls` | `dotnet tool install -g csharp-ls` |
| PHP | `intelephense`, `phpactor` | `npm install -g intelephense` |
| Ruby | `ruby-lsp`, `solargraph` | `gem install ruby-lsp` |
| Lua | `lua-language-server` | your system's package |
| Zig | `zls` | your system's package |
| YAML | `yaml-language-server` | `npm install -g yaml-language-server` |
| Markdown | `marksman` | your system's package |
| Dockerfile | `docker-langserver` | `npm install -g dockerfile-language-server-nodejs` |
| Svelte | `svelteserver` | `npm install -g svelte-language-server typescript@6` |

The next one in the list is tried when one is not installed or does not start. A missing server is
reported once in the status bar (not for Markdown and Dockerfiles); *Settings → Languages* repeats
the install commands and can name another server. `CLYCODY_NO_LSP=1` disables servers,
`CLYCODY_LSP_LOG=<file>` logs every server event.

**Linters** found on your `PATH` run beside the language server:

| Linter | For | Runs |
|---|---|---|
| Clippy | Rust | through `rust-analyzer`, if `cargo clippy` is installed |
| Staticcheck | Go | through `gopls` |
| Ruff | Python | always |
| Oxlint | JS / TS | always |
| Biome | JS / TS / JSON / CSS | in projects with a `biome.json` |
| ESLint | JS / TS | **off by default**: it runs code from the project. Turn it on in *Settings → Linting* if you trust what you open |
| ShellCheck | Shell | through `bash-language-server`, if `shellcheck` is installed |

Turn each on or off in *Settings → Linting*. Any other linter with a language server can be added in
your [config file](docs/config.md#linters).

tree-sitter grammars compiled in by default: Rust, Python, JavaScript/JSX, TypeScript/TSX, JSON,
TOML, Bash, Go, C, C++, Java, C#, PHP, Ruby, Lua, Zig, YAML, HTML, CSS. Each is a Cargo feature of `clycody-syntax` (`lang-rust`, `lang-python`, …), so a
minimal build can drop them.

</details>

## Project

<details>
<summary>Crates</summary>

| Crate | Responsibility |
|---|---|
| `clycody-core` | Buffers, `DocVersion`, undo groups, patch/hunk engine, folding projection (pure Rust) |
| `clycody-syntax` | tree-sitter parses, highlights, fold regions, outlines |
| `clycody-layout` | Binary tiling tree, tabs, docks, hit-testing, keymaps |
| `clycody-lsp` | Async LSP client, debounced `didChange`, versioned diagnostics |
| `clycody-config` | Layered TOML settings, validation, change detection |
| `clycody-agent` | Agent drivers, context manifest, redaction, command sandbox |
| `clycody-ssh` | SSH servers and tunnels through the `ssh` program |
| `clycody-db` | MySQL, PostgreSQL and SQLite databases |
| `clycody-docker` | Docker containers, images and volumes through the `docker` program |
| `clycody-git` | Git status, diffs, staging and commits through the `git` program |
| `clycody-term` | Integrated terminal: programs on PTYs and a terminal emulator |
| `clycody-theme` | Theme files: parsing, inheritance, token lookup; the built-in themes |
| `clycody-tui` | ratatui + crossterm frontend, frame-paced UI loop |
| `clycody-cli` | `clycody` binary: flags, trust, runtime wiring, shutdown |

</details>

**Docs:** [architecture & event loop](docs/architecture.md) ·
[data model](docs/data-model.md) · [keymaps & palette](docs/keymaps.md) ·
[configuration](docs/config.md) · [themes](docs/themes.md) ·
[agent protocol](docs/protocol-agent.md) · [CLI lifecycle & trust](docs/cli-lifecycle.md) ·
[sessions & recovery](docs/session-recovery.md) · [roadmap](docs/roadmap.md) ·
[development guide](docs/development.md)

**Not planned for now:** a graphical debugger, 3-way merge, git graph, an extension marketplace,
embedded scripting.

**Contributing:** start with the [development guide](docs/development.md) (workflow, quality
gate, testing). The screenshots above are captured from the real binary with
[`scripts/readme_shots.py`](scripts/readme_shots.py).

<div align="center">
<sub>MIT licensed · made by the <a href="https://devscafe.org">Dev's Café</a> community</sub>
</div>
