# Keymaps, layout & command palette

Three rules:

1. **One Action ID system** behind every chord, mouse target and palette entry (`split.vertical`, `diff.accept_hunk`, …).
2. **Presets:** `cua` (default, VS Code-familiar) and `vim-lite` — layout/dock/agent chords are identical across presets.
3. **Scoped dispatch:** overlays (palette, hunk review, completion) intercept before panes, panes before global.

Chords are `(Modifiers, KeyCode)` with optional two-step leaders (`Ctrl+K …`). Avoid chords
terminals eat (`Ctrl+S`/`Ctrl+Q` flow control); Kitty/Ghostty/WezTerm enhanced keyboard protocols
are optional, never required.

## `cua` preset

| Scope | Chord | Action |
|---|---|---|
| Global | `Ctrl+P` | `palette.open_files` |
| Global | `Ctrl+Shift+P` / `F1` | `palette.open_commands` |
| Global | `Ctrl+N` / `F2` | `file.new` / `file.rename` |
| Explorer | `N` / `Shift+N` / `Del` | `file.new` / `file.new_folder` / `file.delete` |
| Global | `Ctrl+F` / `Ctrl+H` | `find.open` / `find.replace` |
| Global | `F3` / `Shift+F3` | `find.next` / `find.prev` |
| Global | `Alt+F` / `Ctrl+Shift+F` | `search.workspace` (the Search tab) |
| Global | `Alt+M` | `view.toggle_minimap` |
| Global | `Ctrl+B` | `dock.toggle_left` |
| Global | `Ctrl+T` | `magic.open` (see below) |
| Global | `Ctrl+J` | `dock.toggle_bottom` |
| Global | ``Ctrl+` `` / `Alt+T` | `terminal.toggle` |
| Global | `Alt+Shift+T` | `terminal.new` |
| Global | `Alt+A` / `Alt+Shift+A` | `agents.toggle` / `agents.new` |
| Global | `Alt+U` | `tunnels.toggle` |
| Global | `Alt+S` | `databases.toggle` |
| Global | `F5` | `databases.run` (also `Ctrl+Enter` in the SQL editor) |
| Global | `Alt+D` | `docker.toggle` |
| Global | `Alt+G` | `git.toggle` (`git.commit` has no default key) |
| Split/Tab | `Ctrl+W` / `Alt+Shift+W` | `tab.close_or_pane` (prompts if dirty) |
| Split/Tab | `Ctrl+\` / `Alt+Shift+D` | `split.vertical` |
| Split/Tab | `Alt+Shift+H` | `split.horizontal` |
| Split/Tab | `Alt+Arrow` | `focus.direction` |
| Editor | `Ctrl+Z` / `Ctrl+Shift+Z` | `edit.undo` / `edit.redo` |
| Editor | `F12` / `Shift+F12` | `lsp.goto_def` / `lsp.refs` |
| Editor | `Alt+I` | `lsp.hover` |
| Editor | `Alt+B` | `edit.match_bracket` |
| Editor | `Alt+Shift+I` / `Ctrl+Shift+I` | `edit.format` |
| Global | `Alt+-` | `nav.back` |
| Global | `Ctrl+Shift+M` | `panel.problems` |
| Diff review | `Alt+]` / `Alt+[` | `diff.next_hunk` / `diff.prev_hunk` |
| Diff review | `Alt+A` / `Alt+R` | `diff.accept_hunk` / `diff.reject_hunk` |

## Magic key

One chord, then plain keys (Ctrl may stay held). The active tab gets an outline and nothing moves
until `Enter`.

| Key | Effect |
|---|---|
| Arrows | that side of the group (a new split), then the next group; the opposite arrow goes back |
| `Tab` / `Shift+Tab` | position among the group's tabs |
| `Enter` / `Esc` | move / cancel |
| `Space` | focus the next window: the explorer (if open), then each group. Hold `Ctrl+T` and keep pressing `Space` to go on; from the bottom panel, back to the group |
| `X` | close the tab (twice if it has unsaved changes) |
| `L` | reload the tab: the file from disk, the program from the start, the list again (twice if it has unsaved changes or a running agent) |
| `Z` | the tab takes the whole screen; again, or going to another group or dock, puts all back |
| `S` | swap: arrows or `Tab` choose the other tab, in any group; `Enter` swaps |
| `R` | resize: arrows push the borders of the group, `=` evens them out, `Enter` keeps, `Esc` undoes |
| `J` | toggle the bottom panel |
| `G` | command center (see below) |

Any other key ends the mode and does what it always does. More commands are rows of `COMMANDS` in
`clycody-tui/src/magic.rs`. It works
in terminal tabs too: there, `Ctrl+T` twice sends one `Ctrl+T` to the program. Elsewhere, twice cancels.
Holding it down is not pressing it twice: that has to be within 0.3 s.

## Mouse (SGR 1006)

- Left click tab → focus pane + switch tab; middle click closes; `x` closes with dirty guard.
- `Ctrl+click` in the editor → go to definition; click a bottom panel tab → switch list.
- Drag a scrollbar or the minimap → scroll; click elsewhere on it → jump there.
- Drag split divider / dock handle → resize (clamped).
- Click fold gutter → toggle fold without moving the cursor.
- Wheel → scroll hovered pane; `Shift+Wheel` → horizontal / tab strip.
- Right click → context menu scoped to the target.

## `vim-lite` preset

Adds Normal / Insert / Visual buffer modes and fold motions (`za`, `zc`, `zo`). No Lua/Vimscript.

## Layout

```
+-------------------------------------------------------------------+
| Top bar: workspace | branch | LSP status | agent job pill         |
+------------+---------------------------------------+--------------+
| Left dock  | Tiling tree (binary splits)           | Right dock   |
| Files      |  tab1.rs | tab2*  ||  diff_review     | (optional)   |
| Symbols    |                    ||                  |              |
+------------+---------------------------------------+--------------+
| Bottom dock: Problems | Search results                            |
+-------------------------------------------------------------------+
```

- Dragging a tab onto a pane edge splits it; onto the centre merges into its tab strip.
- Terminals and agents are tabs of the tiling tree. While one has the keyboard, plain `Ctrl+letter`
  and `Alt+letter` chords go to the program; tab and layout actions need another chord.
- Agent output: a tiled `DiffReview` tab next to the target buffer.

## Command palette

| Prefix | Mode |
|---|---|
| *(none)* / `Ctrl+P` | Files (fuzzy, open-tab boost, dirty marker) |
| `>` | Commands (with live keybinding column and scope tag) |
| `@` | Document symbols |
| `:` | Go to line[:col] |
| `!` | Agent quick prompt with selection + context manifest |

Previews open in a transient tab until confirmed or edited. Fuzzy matching runs off the UI thread
against cached indices.

### Command center

`Ctrl+T` `G` (`palette.everything`) opens a window in the middle of the screen with open tabs, every
command and its shortcut, settings, themes, and, once you type, language settings and files.

- `Tab` / `Shift+Tab` go to the next / previous section.
- `Enter` runs, opens or goes there. On/off and choice settings and themes change in place and the
  window stays open; other settings open in the settings window.
- `Left` / `Right` go between the list and the quick actions, the icons on the right: search,
  new terminal, agents. `Up` / `Down` choose, `Enter` or a click runs.
- `>` and `:` work as in the palette.

A new command needs a row in `COMMAND_SECTIONS` (`clycody-tui/src/center.rs`) only if the first part
of its id is new; a test checks it. A quick action is a row of `QUICK` (`quick.rs`) and an icon in
`themes/base/icons.json`.
