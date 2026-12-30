# Configuration

TOML, data-only (no scripting), parsed with serde + toml.

## Precedence (highest wins)

1. CLI flags / env (`--keymap vim-lite`, `--config …`)
2. Project: `<workspace>/.clycody/config.toml`
3. User: `$XDG_CONFIG_HOME/clycody/config.toml` (`%APPDATA%\clycody\config.toml` on Windows)
4. Built-in defaults

## Project trust boundary

Project configs come from untrusted repos.

- **Auto-applied:** `keymap.preset`, `editor.*`, `layout.*`, theme, allowlisted LSP binaries.
- **Needs workspace trust:** `agent.approval_policy` escalation, custom agent driver commands,
  sandbox overrides, keybindings that intercept `agent.*` / `diff.*` approval chords.

## Example

```toml
version = 1

[editor]
tab_size = 4
insert_spaces = true
fold_mode = "ast_or_indent"   # "indent" | "ast_or_indent" | "off"
scroll_lines = 3

[keymap]
preset = "cua"                 # "cua" | "vim-lite"

[[keymap.overrides]]
scope = "global"
chord = "ctrl+alt+d"
action = "dock.toggle_bottom"

[layout]
left_dock_width = 26
bottom_dock_height = 12
min_pane_width = 20
min_pane_height = 6

[lsp.rust]
command = "rust-analyzer"
args = []
debounce_ms = 90

[agent]
default_driver = "local-rpc"
approval_policy = "balanced"   # "strict" | "balanced" | "trusted_repo"
max_context_bytes = 65536
deny_globs = [".env*", "*.pem", "id_rsa*", "**/secrets/**"]
```

## Merge rules

Every layered field is `Option<T>` (`PartialConfig`); after merging, validate into `EffectiveConfig`.

- Scalars/enums: override when `Some`.
- `keymap.overrides`: replace by `(scope, chord)` key.
- `agent.deny_globs`: **union** — layers can add, never remove.

## Hot reload

- Watch files in the background; debounce 150–250 ms (atomic rename saves).
- Parse + validate off-thread (`tab_size` in `1..=16`, known action names, valid chords) → `ConfigGeneration(u64)`.
- Swap atomically via `AppEvent::ConfigReloaded`:
  - **Immediate:** `editor.*`, `keymap.*`, `layout.*`, theme, `deny_globs` additions.
  - **Deferred:** `lsp.*` commands, `agent.default_driver` — marked *pending restart* with a banner action; never kill in-flight edits or jobs.
- On error keep last-known-good config and show a non-blocking diagnostic with line/column.
