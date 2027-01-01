# Themes

A theme is one JSON file. Copy it, send it, drop it in your themes folder: that is the whole
installation. clycody ships 17 themes; their files in
[`crates/clycody-theme/themes/`](../crates/clycody-theme/themes) are also the best examples.

## Choosing a theme

- **Settings window** (`Ctrl+,` / `F10`): *Appearance → Color Theme*. `←`/`→` switch themes
  live; the choice is saved at once. *Preferences: Color Theme* in the palette jumps there.
- **Config file:**

  ```toml
  [appearance]
  theme = "dracula"
  true_color = "auto"   # "on" / "off": off uses the nearest of the 256 standard colours
  ```

- A repository can pick a theme in `.clycody/config.toml` too.

## Your own themes

Theme files live in **`~/.config/clycody/themes/*.json`**, next to `config.toml` (with
`XDG_CONFIG_HOME` set: `$XDG_CONFIG_HOME/clycody/themes`). The file name without `.json` is the
theme's id (`sunset.json` → `theme = "sunset"`); a file named like a built-in theme replaces it.

*Preferences: New Color Theme from Current* writes a starter file that extends the theme you are
using, switches to it and opens it. **Saved changes show up immediately**, and problems in the
file are listed in the status bar. *Preferences: Reload Themes* rescans the folder.

```json
{
  "$schema": "https://raw.githubusercontent.com/devscafecommunity/clycody/main/docs/theme.schema.json",
  "name": "Sunset",
  "type": "dark",
  "extends": "dracula",
  "palette": {
    "background": "#2b1b24",
    "accent": "#ff9e64"
  },
  "styles": {
    "statusBar": { "fg": "#1a1016", "bg": "$accent" },
    "syntax.keyword": { "fg": "$accent", "bold": true },
    "syntax.comment": "#8a6f7f"
  }
}
```

With the `$schema` line, editors that understand JSON Schema (VS Code, Zed, Helix with a JSON
language server…) complete token names and check colours as you type.

### Fields

| Field | Meaning |
|---|---|
| `name` | Display name (required). |
| `type` | `"dark"` or `"light"`. Without `extends`, the theme inherits the built-in `dark` or `light`, so it only needs the tokens it changes. |
| `extends` | Id of another theme (built-in or yours). Everything it sets is inherited. |
| `palette` | Named colours, used anywhere as `"$name"`. A child theme's palette replaces entries of its parent's, so changing `background` above recolours everything Dracula paints with `$background`. Entries can refer to each other. |
| `styles` | Token → style. A style is a colour (the text colour) or an object with `fg`, `bg`, `bold`, `dim`, `italic`, `underline`, `reversed`. Fields merge with the inherited style: `{ "bold": true }` keeps the parent's colours. |
| `icons` | File and folder icons, see [Icons](#icons). |
| `terminal.ansi` | The 16 colours programs in the integrated terminal ask for (black, red, green, yellow, blue, magenta, cyan, white, then the bright ones). 256-colour and RGB output is shown as is. |
| `description`, `author`, `version` | Free text, for people. |

### Colours

`"#rrggbb"` or `"#rgb"`, `"$palette-name"`, `"default"` (the terminal's own colour), an ANSI
name (`"red"`, `"brightBlue"`…, which follow the terminal's palette) or a number 0–255. RGB
colours become the nearest 256-colour when the terminal has no true colour
(`appearance.true_color`).

### Forward compatibility

Tokens are dotted names, and **a missing token falls back to its parent**:
`syntax.keyword.control` → `syntax.keyword`. When clycody learns finer tokens, old themes keep
working, and a theme can already set finer tokens than clycody draws today. Unknown tokens and
sections are warnings, never errors, so a theme written for a newer clycody still loads.

## Icons

The explorer, tabs and file palette show an icon per file type. A terminal can only draw
characters, so an icon is a character, and which ones exist depends on **your terminal's font**:

```toml
[appearance]
icons = "auto"   # "nerd", "unicode" or "off"
```

- `nerd`: real file-type logos. Needs a [Nerd Font](https://www.nerdfonts.com) selected in your
  terminal. If you see boxes or question marks, the font is not a Nerd Font.
- `unicode`: plain symbols (`◆ main.rs`, `¶ README.md`) that most fonts have.
- `auto`: `nerd` in Ghostty and WezTerm, which include the glyphs, else `unicode`. A program cannot
  ask the terminal which font it uses, so with a Nerd Font elsewhere, set `nerd`.

A theme changes icons with an `icons` section. Everything it leaves out is inherited, so a theme
can change one icon, or be only an icon pack on top of another theme:

```json
{
  "name": "Dracula with crabs",
  "extends": "dracula",
  "icons": {
    "extensions": {
      "rs": "🦀",
      "test.ts, spec.ts": { "nerd": "\uf0c3", "unicode": "✓", "fg": "$green" }
    },
    "names": { "Dockerfile": { "fg": "syntax.keyword" } },
    "folders": { "src": { "nerd": "\uf121" } }
  }
}
```

| Field | Icon of |
|---|---|
| `file` | Files without an icon of their own |
| `folder` | Closed folders |
| `folderOpen` | Open folders |
| `extensions` | Files by extension. The longest match wins: `test.ts` before `ts` |
| `names` | Files by their whole name; wins over `extensions` |
| `folders` | Folders by name |
| `actions` | Quick actions of the command center: `search`, `terminal`, `agents`, `tunnels`, `databases`, `docker` |

An icon is a string (used with every font) or an object with `nerd`, `unicode` and `fg`. `fg` is a
[colour](#colours) or a token, such as `"syntax.keyword"`, whose text colour it follows. A glyph is
one character, at most two columns wide; `""` hides the icon. Upper and lower case do not matter,
and one entry can list several names separated by commas. Find Nerd Font codes in the
[cheat sheet](https://www.nerdfonts.com/cheat-sheet); in JSON, `f0c3` is written `"\uf0c3"`, and
codes with five digits are easier to paste as the character itself.

The built-in icons are in
[`themes/base/icons.json`](../crates/clycody-theme/themes/base/icons.json). Their colours are
tokens, so they match every theme, including the colour-vision ones.

## Tokens

| Token | Colours |
|---|---|
| `editor` | Text and background of editors, the explorer and panels |
| `editor.dim` | Line numbers, hints and other secondary text |
| `editor.lineNumber.active` | Line number of the cursor line |
| `editor.selection` | Selected text (usually only a background) |
| `editor.findMatch` | Matches of the find bar, except the selected one |
| `editor.foldMarker` | The … after a folded line |
| `editor.indentGuide` | Indentation guides |
| `editor.indentGuide.active` | Indentation guide of the block with the cursor |
| `bracket.1` | Brackets of the first level, and every third one after it |
| `bracket.2` | Brackets of the second level |
| `bracket.3` | Brackets of the third level |
| `bracket.match` | The pair of brackets at the cursor (on top of their colour) |
| `bracket.unmatched` | Brackets without a pair |
| `tabBar` | Tab strip background and chrome |
| `tab.active` | Active tab of an unfocused group |
| `tab.active.focused` | Active tab of the focused group |
| `tab.inactive` | Other tabs |
| `border` | Split dividers and dock borders |
| `border.active` | Borders of overlays (palette, settings) |
| `border.dragged` | A border being dragged or just resized |
| `dropZone` | Area a dragged tab would land in (background) |
| `scrollbar` | Scrollbar track (background) |
| `scrollbar.thumb` | The part of a scrollbar to drag (background) |
| `minimap` | Text without a syntax colour in the minimap |
| `minimap.viewport` | Part of the minimap on screen (background) |
| `panel.header` | Headers of the explorer and the bottom panel |
| `list.selected` | Selected row of a focused list |
| `list.selected.inactive` | Selected row of an unfocused list |
| `explorer.directory` | Folders in the explorer |
| `match` | Characters matched by a search |
| `git.added` | Added files and lines |
| `git.modified` | Modified and renamed files |
| `git.deleted` | Deleted files and lines, and merge conflicts |
| `git.hunk` | Headings of the parts of a diff |
| `statusBar` | Status bar |
| `statusBar.warning` | Warnings in the status bar |
| `statusBar.item.active` | Status bar button whose panel is open |
| `overlay` | Palette, settings window, hover and completion |
| `overlay.search` | Search box of the settings window |
| `settings.value` | Values in the settings window |
| `settings.modified` | The ● of a changed setting |
| `diagnostic.error` | Errors (icons, gutter, underline colour) |
| `diagnostic.warning` | Warnings |
| `diagnostic.info` | Information |
| `diagnostic.hint` | Hints |
| `syntax.keyword` | Keywords |
| `syntax.function` | Functions and methods |
| `syntax.macro` | Macros |
| `syntax.type` | Types |
| `syntax.string` | Strings |
| `syntax.escape` | Escape sequences in strings |
| `syntax.number` | Numbers |
| `syntax.constant` | Constants and booleans |
| `syntax.builtin` | Built-in names |
| `syntax.tag` | Tags (HTML/JSX) |
| `syntax.comment` | Comments |
| `syntax.property` | Fields and properties |
| `syntax.label` | Labels and lifetimes |
| `syntax.operator` | Operators |
| `syntax.punctuation` | Brackets and punctuation |
| `syntax.attribute` | Attributes and decorators |
| `markdown.heading` | Headings (level 4 and below) |
| `markdown.heading1` | Level 1 headings |
| `markdown.heading2` | Level 2 headings |
| `markdown.heading3` | Level 3 headings |
| `markdown.code` | Inline code |
| `markdown.codeBlock` | Code block background |
| `markdown.link` | Links |
| `markdown.marker` | Bullets, quote bars and rules |
| `markdown.alert.note` | > [!NOTE] |
| `markdown.alert.tip` | > [!TIP] |
| `markdown.alert.important` | > [!IMPORTANT] |
| `markdown.alert.warning` | > [!WARNING] |
| `markdown.alert.caution` | > [!CAUTION] |

## Built-in themes

| Id | Name | |
|---|---|---|
| `colorblind-achromatopsia` | Colorblind: Achromatopsia | No colour at all: black, white and greys only; dim background for light sensitivity; meaning by lightness and attributes. |
| `colorblind-deuteranomaly` | Colorblind: Deuteranomaly | Weak green cones: blue/orange/yellow with some bluish green; problems differ by symbol and lightness. |
| `colorblind-deuteranopia` | Colorblind: Deuteranopia | No green cones: only blue, sky, orange and yellow, plus lightness; no red/green/brown pairs. |
| `colorblind-monochromacy` | Colorblind: Monochromacy | One working cone type: near-greys with a faint blue tint, meaning carried by lightness, bold, italic and underline. |
| `colorblind-protanomaly` | Colorblind: Protanomaly | Weak red cones (reds look darker): bright oranges instead of reds, blue/yellow contrast. |
| `colorblind-protanopia` | Colorblind: Protanopia | No red cones (red reads as black or dark grey): no reds at all; bright yellow/orange against blues. |
| `colorblind-tritanomaly` | Colorblind: Tritanomaly | Weak blue cones: reds, pinks and cyans instead of blue/green and yellow/light-red pairs. |
| `colorblind-tritanopia` | Colorblind: Tritanopia | No blue cones (blue looks green, yellow looks grey or violet): only reds, pinks, cyan-greys and lightness. |
| `cyberpunk` | Cyberpunk | Deep purple night with neon magenta, cyan and yellow. |
| `dark` | Dark | The default: your terminal's own background and colours, with 256-colour accents. Every token is set here, so it is the base of all dark themes. |
| `dracula` | Dracula | The Dracula palette (draculatheme.com). |
| `flashbang` | Flashbang | Bright white with maximum contrast: black text, strong colours. |
| `hacking` | Hacking | Green phosphor on black. |
| `light` | Light | A calm light theme. |
| `midnight` | Midnight | For coding at night in a dark room: dim, warm and low-glare (no bright bars, no pure white). |
| `nightsqueeze` | Night Squeeze | Pure black with bright, high-contrast colours. |
| `prismarine` | Prismarine | Cyan and blue-green, like the sea. |

The built-in files are generated by [`scripts/gen_themes.py`](../scripts/gen_themes.py) from one
token → palette-role template (`dark.json` is written by hand); edit the script, not the JSON.

### About the colour-vision themes

They follow three rules, checked by the test suite with simulations of each condition:

1. **Never only hue.** Errors, warnings and information differ by symbol (`✖ ⚠ ℹ`), lightness and
   attributes (bold, underline) as well as colour.
2. **Use the axis the eye keeps.** Red–green conditions (deuteranomaly, deuteranopia,
   protanomaly, protanopia) get blue, sky blue, orange and yellow (the Okabe–Ito palette);
   protan themes avoid deep reds, which look dark. Blue–yellow conditions (tritanomaly,
   tritanopia) get reds, pinks and cyans. The *-anomaly* variants keep a little more colour than
   the *-opia* ones.
3. **Without colour, lightness and attributes carry meaning.** Monochromacy (a faint blue tint)
   and achromatopsia (pure greys, a dim background for light sensitivity) tell tokens apart by
   brightness, bold, italic and underline; errors are shown reversed.

If one of them does not work for your eyes, `extends` it and change the tokens that bother you,
and please open an issue: these themes should be tuned by the people who use them.
