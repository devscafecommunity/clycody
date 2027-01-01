# Configuration

TOML, data-only (no scripting), parsed with serde + toml in `clycody-config`.

## Precedence (highest wins)

1. CLI flags: `--set KEY=VALUE` (repeatable; the value is TOML, e.g. `--set editor.tab_size=2`)
2. Project: `<workspace>/.clycody/config.toml`
3. User: `$XDG_CONFIG_HOME/clycody/config.toml` (default `~/.config/…`, `%APPDATA%\clycody\config.toml`
   on Windows), or the file given with `--config FILE`
4. Built-in defaults

## Project trust boundary

Project configs come from untrusted repos. Until workspace trust exists (Phase 3):

- **Applied:** `editor.*`, `files.*`, `layout.*`, `keymap.preset`, `lsp.*.debounce_ms`.
- **Ignored, with a status-bar notice:** `lsp.*.command`, `lsp.*.args`, `lint.*` (they run programs) and
  `keymap.overrides` (they could rebind keys behind your back).
- Files that are not regular files or are larger than 1 MiB are refused.

## Settings

The settings window (`Ctrl+,` / `F10`) edits these files for you: it writes only the keys you
change, keeps your comments and formatting, validates the result before saving, and removes keys
you reset. Shortcuts changed there become `[[keymap.overrides]]` entries in the user file.

The values below are the defaults, except for the override and `[lsp.*]` examples.

```toml
version = 1

[editor]
tab_size = 4                   # 1 to 16
insert_spaces = true           # false: Tab inserts a tab character
scroll_off = 3                 # lines kept visible around the cursor, 0 to 100
scroll_lines = 3               # lines per wheel notch, 1 to 100
auto_complete = true           # false: completion only opens with Ctrl+Space
auto_close = true              # close brackets, quotes and tags while typing
detect_indent = true           # indent like the file, or as its language usually does; false: always tab_size
indent_guides = true           # lines that show the indentation
bracket_colors = true          # a colour per level of brackets; those without a pair marked
minimap = true                 # miniature of the file, in panes of 80 columns or more
fold_mode = "auto"             # "auto" (syntax tree, else indentation), "indent" or "off"

[files]
auto_save = false              # save half a second after the last key; not over a file changed by something else
hide_ignored = false           # true: leave out of the explorer, Go to File and search what .gitignore excludes

[format]
on_save = false                # format files when they are saved
run_project_code = false       # let Prettier run plugins and .js configurations of the project (user config only)

[layout]
left_dock_width = 28           # 3 to 500
bottom_dock_height = 10        # 3 to 200
min_pane_width = 20            # 5 to 200
min_pane_height = 4            # 2 to 100

[appearance]
theme = "dark"                 # a built-in theme or a file in ~/.config/clycody/themes (docs/themes.md)
true_color = "auto"            # "auto", "on" or "off" (nearest of the 256 standard colours)
icons = "auto"                 # "auto", "nerd" (needs a Nerd Font), "unicode" or "off" (docs/themes.md#icons)

[keymap]
preset = "cua"                 # the only preset so far

[[keymap.overrides]]
scope = "global"               # "global" | "editor" | "explorer" | "palette"
chord = "ctrl+alt+d"
action = "dock.toggle_bottom"  # or "none" to remove the keys' binding

[lsp.rust]                     # one table per server group, see below
command = "rust-analyzer"
args = []
debounce_ms = 90               # delay between an edit and didChange, 0 to 5000 (default 120)
```

`[lsp.*]` groups: `rust`, `python`, `typescript` (also JS/JSX/TSX), `json`, `toml`, `shellscript`, `go`,
`c` (also C++), `java`, `csharp`, `php`, `ruby`, `lua`, `zig`, `yaml`, `html`, `css` (also SCSS and
Less), `markdown`, `dockerfile`, `svelte`. With `command` or `args` set, only that server is tried.

### Linters

```toml
[lint.eslint]                  # clippy, staticcheck, ruff, oxlint, biome, eslint
enabled = true                 # all but eslint are on by default

[lint.ruff]
command = "/path/to/.venv/bin/ruff"  # the built-in arguments stay if the program has the same name

[lint.typos]                   # any other one that speaks LSP
command = "typos-lsp"
args = []
languages = ["*"]              # LSP language ids, or "*" for every known language
```

Linters only report problems; completion and navigation go to the `[lsp.*]` server. A linter that is
not installed is reported only if you set `enabled = true` or a `command`. ESLint runs code from the
project you open, which is why it is off by default.

Action IDs are listed in `clycody-layout/src/keymap.rs`. In `[lsp.*]`, an absent `command` keeps the
built-in one; absent `args` keep the built-in ones only while the command is the built-in one.

Planned, rejected as unknown until implemented: `editor.fold_mode`, the `vim-lite` preset, and

```toml
[agent]
default_driver = "local-rpc"
approval_policy = "balanced"   # "strict" | "balanced" | "trusted_repo"
max_context_bytes = 65536
deny_globs = [".env*", "*.pem", "id_rsa*", "**/secrets/**"]
```

## Merge rules

Every layered field is optional (`PartialConfig`) and validated while parsing; the merged result is
`Config`.

- Scalars/enums: the highest layer that sets them wins.
- `keymap.overrides`: applied over the winning preset, replacing by `(scope, chord)`.
- `agent.deny_globs` (planned): **union** — layers can add, never remove.

## Errors

Unknown keys, bad values and syntax errors are reported in the status bar as
`User config:LINE:COLUMN: message`. At startup only the broken layer is skipped; on reload the
previous settings stay in effect. Invalid `--set` values and a missing `--config` file stop clycody
with exit code 2.

## Hot reload

- A background thread polls both files (modification time and size) every 200 ms and reloads once a
  change has settled for one interval. Polling covers files that do not exist yet and atomic renames.
- The result reaches the UI thread as `AppEvent::ConfigReloaded`.
  - **Immediate:** `editor.*`, `files.*`, `keymap.*`, `layout.*`, `lsp.*.debounce_ms`. A dock you resized by hand
    only moves if its own setting changed.
  - **Deferred:** `lsp.*.command`, `args` and `lint.*` need a restart; the status bar says so.
