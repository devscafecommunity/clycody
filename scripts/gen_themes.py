"""Generates the built-in theme files (crates/clycody-theme/themes/*.json).

Usage: python3 scripts/gen_themes.py crates/clycody-theme/themes

Every theme shares one token → palette-role template, so the files read the
same way and are easy to copy and edit. `dark.json` is written by hand (it
keeps the terminal's own background and the classic 256-colour look).
"""
import json, os, sys

OUT = sys.argv[1]

TEMPLATE = {
    "editor": {"fg": "$fg", "bg": "$bg"},
    "editor.dim": "$dim",
    "editor.lineNumber.active": "$fgBright",
    "editor.selection": {"bg": "$selection"},
    "editor.findMatch": {"fg": "$bg", "bg": "$match"},
    "editor.foldMarker": {"fg": "$fgBright", "bg": "$bg3"},
    "editor.indentGuide": "$bg4",
    "editor.indentGuide.active": "$dim",
    "bracket.1": "$accent",
    "bracket.2": "$match",
    "bracket.3": "$info",
    "bracket.match": {"bg": "$bg4", "bold": True, "underline": True},
    "bracket.unmatched": {"fg": "$error", "bold": True, "underline": True},
    "tabBar": {"fg": "$dim", "bg": "$bg2"},
    "tab.active": {"fg": "$fg", "bg": "$bg3"},
    "tab.active.focused": {"fg": "$fgBright", "bg": "$bg4", "bold": True},
    "tab.inactive": {"fg": "$dim", "bg": "$bg2"},
    "border": "$border",
    "border.active": "$accent",
    "border.dragged": {"fg": "$accent2", "bold": True},
    "dropZone": {"bg": "$selection"},
    "scrollbar": {"bg": "$bg"},
    "scrollbar.thumb": {"bg": "$bg4"},
    "minimap": "$dim",
    "minimap.viewport": {"bg": "$bg3"},
    "panel.header": {"fg": "$fg", "bold": True},
    "list.selected": {"fg": "$fgBright", "bg": "$selection"},
    "list.selected.inactive": {"bg": "$bg3"},
    "explorer.directory": "$directory",
    "match": {"fg": "$match", "bold": True},
    "git.added": "$ok",
    "git.modified": "$warning",
    "git.deleted": "$error",
    "git.hunk": "$info",
    "statusBar": {"fg": "$statusFg", "bg": "$statusBg"},
    "statusBar.warning": {"fg": "$warnFg", "bg": "$warning"},
    "statusBar.item.active": {"fg": "$statusFg", "bg": "$statusActive", "bold": True},
    "overlay": {"fg": "$fg", "bg": "$bg3"},
    "overlay.search": {"fg": "$fgBright", "bg": "$bg4"},
    "settings.value": "$accent2",
    "settings.modified": "$warning",
    "diagnostic.error": "$error",
    "diagnostic.warning": "$warning",
    "diagnostic.info": "$info",
    "diagnostic.hint": "$dim",
    "syntax.keyword": "$keyword",
    "syntax.function": "$function",
    "syntax.macro": "$macro",
    "syntax.type": "$type",
    "syntax.string": "$string",
    "syntax.escape": "$escape",
    "syntax.number": "$number",
    "syntax.constant": "$constant",
    "syntax.builtin": "$constant",
    "syntax.tag": "$keyword",
    "syntax.comment": {"fg": "$comment", "italic": True},
    "syntax.property": "$property",
    "syntax.label": "$property",
    "syntax.operator": "$operator",
    "syntax.punctuation": "$punctuation",
    "syntax.attribute": "$attribute",
    "markdown.heading": {"fg": "$fgBright", "bold": True},
    "markdown.heading1": {"fg": "$h1", "bold": True},
    "markdown.heading2": {"fg": "$h2", "bold": True},
    "markdown.heading3": {"fg": "$h3", "bold": True},
    "markdown.code": {"fg": "$string", "bg": "$bg3"},
    "markdown.codeBlock": {"bg": "$bg2"},
    "markdown.link": {"fg": "$link", "underline": True},
    "markdown.marker": "$dim",
    "markdown.alert.note": {"fg": "$info", "bold": True},
    "markdown.alert.tip": {"fg": "$ok", "bold": True},
    "markdown.alert.important": {"fg": "$keyword", "bold": True},
    "markdown.alert.warning": {"fg": "$warning", "bold": True},
    "markdown.alert.caution": {"fg": "$error", "bold": True},
}

def theme(id, name, kind, desc, p, ansi, extra=None):
    styles = json.loads(json.dumps(TEMPLATE))
    for k, v in (extra or {}).items():
        styles[k] = v
    doc = {
        "$schema": "https://raw.githubusercontent.com/devscafecommunity/clycody/main/docs/theme.schema.json",
        "name": name,
        "type": kind,
        "description": desc,
        "palette": p,
        "styles": styles,
        "terminal": {"ansi": ansi},
    }
    with open(os.path.join(OUT, f"{id}.json"), "w") as f:
        json.dump(doc, f, indent=2, ensure_ascii=False)
        f.write("\n")

def pal(**kw):
    roles = ["bg", "bg2", "bg3", "bg4", "fg", "fgBright", "dim", "border", "selection", "accent", "accent2",
             "statusBg", "statusFg", "statusActive", "warnFg", "error", "warning", "info", "ok", "match",
             "directory", "keyword", "function", "macro", "type", "string", "escape", "number", "constant",
             "comment", "property", "operator", "punctuation", "attribute", "h1", "h2", "h3", "link"]
    missing = [r for r in roles if r not in kw]
    assert not missing, missing
    return {r: kw[r] for r in roles} | {k: v for k, v in kw.items() if k not in roles}

# ---------------------------------------------------------------- dracula
theme("dracula", "Dracula", "dark", "The Dracula palette (draculatheme.com).", pal(
    background="#282a36", currentLine="#44475a", foreground="#f8f8f2", commentColor="#6272a4",
    cyan="#8be9fd", green="#50fa7b", orange="#ffb86c", pink="#ff79c6", purple="#bd93f9",
    red="#ff5555", yellow="#f1fa8c",
    bg="$background", bg2="#21222c", bg3="#343746", bg4="$currentLine", fg="$foreground", fgBright="#ffffff",
    dim="$commentColor", border="#191a21", selection="$currentLine", accent="$purple", accent2="$pink",
    statusBg="#191a21", statusFg="$foreground", statusActive="$purple", warnFg="#282a36",
    error="$red", warning="$orange", info="$cyan", ok="$green", match="$yellow", directory="$purple",
    keyword="$pink", function="$green", macro="$cyan", type="$cyan", string="$yellow", escape="$pink",
    number="$purple", constant="$purple", comment="$commentColor", property="$foreground", operator="$pink",
    punctuation="$foreground", attribute="$green", h1="$purple", h2="$pink", h3="$cyan", link="$cyan"),
    ["#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2",
     "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5", "#d6acff", "#ff92df", "#a4ffff", "#ffffff"],
    {"syntax.type": {"fg": "$cyan", "italic": True}, "syntax.builtin": {"fg": "$cyan", "italic": True},
     "syntax.label": {"fg": "$purple", "italic": True}, "statusBar.item.active": {"fg": "#282a36", "bg": "$purple", "bold": True}})

# ---------------------------------------------------------------- cyberpunk
theme("cyberpunk", "Cyberpunk", "dark", "Deep purple night with neon magenta, cyan and yellow.", pal(
    neonPink="#ff2a6d", neonMagenta="#ff00ff", neonPurple="#b026ff", neonCyan="#00f0ff", neonYellow="#f3e600",
    neonGreen="#39ff14", neonOrange="#ff8c00",
    bg="#0d0221", bg2="#08011a", bg3="#1a0b3a", bg4="#2a1257", fg="#e8e3ff", fgBright="#ffffff",
    dim="#7a6aa8", border="#3d1f7a", selection="#3d1f7a", accent="$neonMagenta", accent2="$neonCyan",
    statusBg="$neonPurple", statusFg="#ffffff", statusActive="$neonMagenta", warnFg="#0d0221",
    error="$neonPink", warning="$neonYellow", info="$neonCyan", ok="$neonGreen", match="$neonYellow",
    directory="$neonPurple", keyword="$neonMagenta", function="$neonCyan", macro="$neonOrange", type="$neonPurple",
    string="$neonYellow", escape="$neonOrange", number="$neonPink", constant="$neonPink", comment="#6c5b9e",
    property="#c9a6ff", operator="$neonMagenta", punctuation="#a99fd6", attribute="$neonOrange",
    h1="$neonMagenta", h2="$neonCyan", h3="$neonYellow", link="$neonCyan"),
    ["#1a0b3a", "#ff2a6d", "#39ff14", "#f3e600", "#7b61ff", "#ff00ff", "#00f0ff", "#e8e3ff",
     "#5a4a8a", "#ff5c8a", "#7dff5c", "#fff35c", "#a28bff", "#ff5cff", "#5cf6ff", "#ffffff"],
    {"syntax.keyword": {"fg": "$neonMagenta", "bold": True}})

# ---------------------------------------------------------------- flashbang
theme("flashbang", "Flashbang", "light", "Bright white with maximum contrast: black text, strong colours.", pal(
    bg="#ffffff", bg2="#e6e6e6", bg3="#f0f0f0", bg4="#d0d0d0", fg="#000000", fgBright="#000000",
    dim="#4a4a4a", border="#000000", selection="#9ccaff", accent="#0000c8", accent2="#6a00a8",
    statusBg="#000000", statusFg="#ffffff", statusActive="#0000c8", warnFg="#000000",
    error="#c00000", warning="#8a5200", info="#0050c8", ok="#006400", match="#c00000",
    directory="#0000c8", keyword="#0000c8", function="#6a00a8", macro="#8b0057", type="#005f5f",
    string="#a31515", escape="#c00000", number="#0050a0", constant="#0050a0", comment="#3d6b00",
    property="#00406e", operator="#000000", punctuation="#000000", attribute="#7a3e00",
    h1="#0000c8", h2="#6a00a8", h3="#005f5f", link="#0000ee"),
    ["#000000", "#c00000", "#006400", "#8a5a00", "#0000c8", "#8b008b", "#006b6b", "#d0d0d0",
     "#4a4a4a", "#e00000", "#008000", "#a06a00", "#0030ff", "#b000b0", "#008b8b", "#ffffff"],
    {"syntax.keyword": {"fg": "$keyword", "bold": True}, "statusBar.warning": {"fg": "#ffffff", "bg": "#c00000", "bold": True},
     "border": {"fg": "#000000", "bold": True}})

# ---------------------------------------------------------------- nightsqueeze
theme("nightsqueeze", "Night Squeeze", "dark", "Pure black with bright, high-contrast colours.", pal(
    bg="#000000", bg2="#0a0a0a", bg3="#141414", bg4="#2a2a2a", fg="#ffffff", fgBright="#ffffff",
    dim="#b0b0b0", border="#6fc3df", selection="#264f78", accent="#6fc3df", accent2="#ffd700",
    statusBg="#000000", statusFg="#ffffff", statusActive="#264f78", warnFg="#000000",
    error="#ff4f4f", warning="#ffd700", info="#4fc1ff", ok="#3dff9e", match="#ffd700",
    directory="#4fc1ff", keyword="#00d7ff", function="#ffd700", macro="#ff9e3b", type="#3dff9e",
    string="#ffa657", escape="#ff6ac1", number="#b5f4a5", constant="#ff6ac1", comment="#8cc77a",
    property="#9cdcfe", operator="#ffffff", punctuation="#e0e0e0", attribute="#ff9e3b",
    h1="#00d7ff", h2="#ffd700", h3="#3dff9e", link="#4fc1ff"),
    ["#000000", "#ff4f4f", "#3dff9e", "#ffd700", "#4fc1ff", "#ff6ac1", "#00d7ff", "#e0e0e0",
     "#808080", "#ff7a7a", "#7dffbe", "#ffe866", "#8ad4ff", "#ff9ad6", "#66e6ff", "#ffffff"],
    {"syntax.keyword": {"fg": "$keyword", "bold": True}, "statusBar": {"fg": "#ffffff", "bg": "#000000", "bold": True},
     "border": {"fg": "#6fc3df", "bold": True}})

# ---------------------------------------------------------------- light
theme("light", "Light", "light", "A calm light theme.", pal(
    bg="#ffffff", bg2="#f3f4f6", bg3="#f6f8fa", bg4="#e3e6ea", fg="#1f2328", fgBright="#000000",
    dim="#6e7781", border="#d0d7de", selection="#cce4ff", accent="#0969da", accent2="#8250df",
    statusBg="#0969da", statusFg="#ffffff", statusActive="#0550ae", warnFg="#1f2328",
    error="#cf222e", warning="#9a6700", info="#0969da", ok="#1a7f37", match="#bc4c00",
    directory="#0969da", keyword="#cf222e", function="#8250df", macro="#953800", type="#953800",
    string="#0a3069", escape="#116329", number="#0550ae", constant="#0550ae", comment="#6e7781",
    property="#0550ae", operator="#cf222e", punctuation="#1f2328", attribute="#116329",
    h1="#0969da", h2="#8250df", h3="#1a7f37", link="#0969da"),
    ["#24292f", "#cf222e", "#116329", "#4d2d00", "#0969da", "#8250df", "#1b7c83", "#6e7781",
     "#57606a", "#a40e26", "#1a7f37", "#633c01", "#218bff", "#a475f9", "#3192aa", "#8c959f"])

# ---------------------------------------------------------------- midnight
theme("midnight", "Midnight", "dark", "For coding at night in a dark room: dim, warm and low-glare (no bright bars, no pure white).", pal(
    bg="#0b0e14", bg2="#090b10", bg3="#121620", bg4="#1a1f2b", fg="#a9b1c2", fgBright="#c5ccd8",
    dim="#4b5263", border="#1a1f2b", selection="#1f2a3a", accent="#5c7a99", accent2="#9a8a6a",
    statusBg="#0f131a", statusFg="#7d8698", statusActive="#1f2a3a", warnFg="#0b0e14",
    error="#b5615f", warning="#b8935a", info="#5c8aa8", ok="#6f8f5f", match="#c2a06a",
    directory="#6f8ca8", keyword="#8f7fb8", function="#b8a36a", macro="#a3806a", type="#6f9fae",
    string="#8a9f6f", escape="#a3806a", number="#b98a6a", constant="#b98a6a", comment="#4f5b66",
    property="#8296ab", operator="#8a93a6", punctuation="#6c7488", attribute="#a3806a",
    h1="#8fa3c2", h2="#a8977a", h3="#8a9f6f", link="#6f8ca8"),
    ["#121620", "#b5615f", "#6f8f5f", "#b8935a", "#5c7a99", "#8f7fb8", "#5f9a9a", "#a9b1c2",
     "#3a4150", "#c27a78", "#82a372", "#c7a670", "#7591ad", "#a293c7", "#73adad", "#c5ccd8"])

# ---------------------------------------------------------------- hacking
theme("hacking", "Hacking", "dark", "Green phosphor on black.", pal(
    bg="#030603", bg2="#020402", bg3="#0a140a", bg4="#112411", fg="#33ff66", fgBright="#b3ffc6",
    dim="#1a7a33", border="#0f3d1a", selection="#134d1f", accent="#00ff41", accent2="#ccff00",
    statusBg="#00ff41", statusFg="#000000", statusActive="#ccff00", warnFg="#000000",
    error="#ff3333", warning="#ffcc00", info="#66ffcc", ok="#00ff41", match="#ccff00",
    directory="#00ff41", keyword="#00ff41", function="#ccffcc", macro="#99ff00", type="#66ffcc",
    string="#a8e86f", escape="#ccff00", number="#d4ff7a", constant="#7affb2", comment="#2e8b57",
    property="#8cffaa", operator="#33ff66", punctuation="#22aa44", attribute="#99ff00",
    h1="#00ff41", h2="#ccff00", h3="#66ffcc", link="#66ffcc"),
    ["#020402", "#ff3333", "#00ff41", "#ccff00", "#00cc88", "#66ff99", "#66ffcc", "#33ff66",
     "#1a7a33", "#ff6666", "#5cff85", "#e0ff5c", "#33ffaa", "#99ffbb", "#99ffe0", "#b3ffc6"],
    {"syntax.keyword": {"fg": "$keyword", "bold": True}})

# ---------------------------------------------------------------- prismarine
theme("prismarine", "Prismarine", "dark", "Cyan and blue-green, like the sea.", pal(
    bg="#0f1e24", bg2="#0b171c", bg3="#163038", bg4="#1e3f48", fg="#cfeeee", fgBright="#f0ffff",
    dim="#5f8f94", border="#1e3f48", selection="#1e4a52", accent="#48cae4", accent2="#4fd6be",
    statusBg="#2a9d8f", statusFg="#08161a", statusActive="#48cae4", warnFg="#08161a",
    error="#ff6b6b", warning="#ffd166", info="#48cae4", ok="#4fd6be", match="#ffd166",
    directory="#48cae4", keyword="#4fd6be", function="#7fdbff", macro="#90e0ef", type="#2ec4b6",
    string="#b8f2c8", escape="#ffd166", number="#ffd166", constant="#66d9e8", comment="#4d7c80",
    property="#9be7ff", operator="#4fd6be", punctuation="#8fb8bb", attribute="#90e0ef",
    h1="#48cae4", h2="#4fd6be", h3="#ffd166", link="#7fdbff"),
    ["#0b171c", "#ff6b6b", "#4fd6be", "#ffd166", "#48a9e4", "#9b8cff", "#48cae4", "#cfeeee",
     "#3d6268", "#ff8f8f", "#7fe6d2", "#ffe099", "#7cc4f0", "#b8adff", "#7fdbff", "#f0ffff"])

# ---------------------------------------------------------------- colour vision
# Principles: never encode meaning only in hue; distinguish problems by symbol,
# lightness and attribute too; pick hues along the axis each condition keeps.
OKABE = dict(orange="#e69f00", sky="#56b4e9", bluishGreen="#009e73", yellow="#f0e442",
             blue="#0072b2", vermillion="#d55e00", reddishPurple="#cc79a7")
DARK_BASE = dict(bg="#16181d", bg2="#101216", bg3="#1f2229", bg4="#2a2e37", fg="#e6e6e6", fgBright="#ffffff",
                 dim="#8a8f98", border="#2a2e37", selection="#26405e")

def cvd(id, name, desc, roles, ansi, extra=None):
    p = dict(OKABE) | DARK_BASE | roles
    theme(id, name, "dark", desc, pal(**p), ansi, {
        "syntax.keyword": {"fg": "$keyword", "bold": True},
        "diagnostic.error": {"fg": "$error", "bold": True},
    } | (extra or {}))

# Red–green (deutan and protan): blue–yellow axis. The "-anomaly" variants keep
# a little bluish green; the "-opia" ones avoid green entirely.
cvd("colorblind-deuteranomaly", "Colorblind: Deuteranomaly",
    "Weak green cones: blue/orange/yellow with some bluish green; problems differ by symbol and lightness.",
    dict(accent="$sky", accent2="$orange", statusBg="$blue", statusFg="#ffffff", statusActive="#005a8c", warnFg="#000000",
         error="$vermillion", warning="$yellow", info="$sky", ok="$bluishGreen", match="$yellow", directory="$sky",
         keyword="$sky", function="$orange", macro="$reddishPurple", type="$bluishGreen", string="$yellow",
         escape="$orange", number="$reddishPurple", constant="$reddishPurple", comment="#8a8f98", property="#9cc9ee",
         operator="#e6e6e6", punctuation="#b0b4bb", attribute="$orange", h1="$sky", h2="$orange", h3="$yellow", link="$sky"),
    ["#1f2229", "#d55e00", "#009e73", "#f0e442", "#0072b2", "#cc79a7", "#56b4e9", "#e6e6e6",
     "#5c616b", "#ff7a26", "#1ac99a", "#fff27a", "#2b9de0", "#e39cc4", "#8fd0f5", "#ffffff"])
cvd("colorblind-deuteranopia", "Colorblind: Deuteranopia",
    "No green cones: only blue, sky, orange and yellow, plus lightness; no red/green/brown pairs.",
    dict(accent="$sky", accent2="$orange", statusBg="$blue", statusFg="#ffffff", statusActive="#005a8c", warnFg="#000000",
         error="$orange", warning="$yellow", info="$sky", ok="#9ecbff", match="$yellow", directory="$sky",
         keyword="$sky", function="$orange", macro="#a39cff", type="#9ecbff", string="$yellow",
         escape="$orange", number="#a39cff", constant="#a39cff", comment="#8a8f98", property="#c6dcf5",
         operator="#e6e6e6", punctuation="#b0b4bb", attribute="$orange", h1="$sky", h2="$orange", h3="$yellow", link="$sky"),
    ["#1f2229", "#e69f00", "#56b4e9", "#f0e442", "#0072b2", "#a39cff", "#9ecbff", "#e6e6e6",
     "#5c616b", "#ffb733", "#8fd0f5", "#fff27a", "#2b9de0", "#c4bfff", "#c6e2ff", "#ffffff"],
    {"diagnostic.error": {"fg": "$error", "bold": True, "underline": True}})
cvd("colorblind-protanomaly", "Colorblind: Protanomaly",
    "Weak red cones (reds look darker): bright oranges instead of reds, blue/yellow contrast.",
    dict(accent="$sky", accent2="$yellow", statusBg="$blue", statusFg="#ffffff", statusActive="#005a8c", warnFg="#000000",
         error="#ff8c1a", warning="$yellow", info="$sky", ok="$bluishGreen", match="$yellow", directory="$sky",
         keyword="$sky", function="$yellow", macro="#a39cff", type="$bluishGreen", string="#ffb84d",
         escape="#ff8c1a", number="#a39cff", constant="#a39cff", comment="#8a8f98", property="#9cc9ee",
         operator="#e6e6e6", punctuation="#b0b4bb", attribute="#ffb84d", h1="$sky", h2="$yellow", h3="#ffb84d", link="$sky"),
    ["#1f2229", "#ff8c1a", "#009e73", "#f0e442", "#0072b2", "#a39cff", "#56b4e9", "#e6e6e6",
     "#5c616b", "#ffa64d", "#1ac99a", "#fff27a", "#2b9de0", "#c4bfff", "#8fd0f5", "#ffffff"])
cvd("colorblind-protanopia", "Colorblind: Protanopia",
    "No red cones (red reads as black or dark grey): no reds at all; bright yellow/orange against blues.",
    dict(accent="$sky", accent2="$yellow", statusBg="$blue", statusFg="#ffffff", statusActive="#005a8c", warnFg="#000000",
         error="#ffb000", warning="#fff27a", info="$sky", ok="#9ecbff", match="#fff27a", directory="$sky",
         keyword="$sky", function="#fff27a", macro="#a39cff", type="#9ecbff", string="#ffb000",
         escape="#ffd27a", number="#a39cff", constant="#a39cff", comment="#8a8f98", property="#c6dcf5",
         operator="#e6e6e6", punctuation="#b0b4bb", attribute="#ffd27a", h1="$sky", h2="#ffb000", h3="#fff27a", link="$sky"),
    ["#1f2229", "#ffb000", "#56b4e9", "#fff27a", "#0072b2", "#a39cff", "#9ecbff", "#e6e6e6",
     "#5c616b", "#ffc94d", "#8fd0f5", "#fff6a3", "#2b9de0", "#c4bfff", "#c6e2ff", "#ffffff"],
    {"diagnostic.error": {"fg": "$error", "bold": True, "underline": True}})
# Blue–yellow (tritan): red–cyan axis.
cvd("colorblind-tritanomaly", "Colorblind: Tritanomaly",
    "Weak blue cones: reds, pinks and cyans instead of blue/green and yellow/light-red pairs.",
    dict(accent="#4dd0e1", accent2="#ff6b9a", statusBg="#b3264d", statusFg="#ffffff", statusActive="#d81b60", warnFg="#000000",
         error="#ff3b30", warning="#4dd0e1", info="#e6e6e6", ok="#80deea", match="#ff6b9a", directory="#4dd0e1",
         keyword="#ff6b9a", function="#4dd0e1", macro="#ff9e80", type="#80deea", string="#ffab91",
         escape="#ff6b9a", number="#f48fb1", constant="#f48fb1", comment="#8a8f98", property="#b2ebf2",
         operator="#e6e6e6", punctuation="#b0b4bb", attribute="#ff9e80", h1="#ff6b9a", h2="#4dd0e1", h3="#ffab91", link="#4dd0e1"),
    ["#1f2229", "#ff3b30", "#4dd0e1", "#ffab91", "#80deea", "#ff6b9a", "#26c6da", "#e6e6e6",
     "#5c616b", "#ff6b61", "#80deea", "#ffccbc", "#b2ebf2", "#ff9ec0", "#4dd0e1", "#ffffff"])
cvd("colorblind-tritanopia", "Colorblind: Tritanopia",
    "No blue cones (blue looks green, yellow looks grey or violet): only reds, pinks, cyan-greys and lightness.",
    dict(accent="#00bcd4", accent2="#ff4081", statusBg="#b3264d", statusFg="#ffffff", statusActive="#d81b60", warnFg="#000000",
         error="#ff1744", warning="#e0e0e0", info="#00bcd4", ok="#80cbc4", match="#ff4081", directory="#00bcd4",
         keyword="#ff4081", function="#e0e0e0", macro="#ff8a80", type="#00bcd4", string="#ff8a80",
         escape="#ff4081", number="#f8bbd0", constant="#f8bbd0", comment="#8a8f98", property="#80cbc4",
         operator="#e0e0e0", punctuation="#b0b4bb", attribute="#ff8a80", h1="#ff4081", h2="#00bcd4", h3="#ff8a80", link="#00bcd4"),
    ["#1f2229", "#ff1744", "#00bcd4", "#e0e0e0", "#80cbc4", "#ff4081", "#4dd0e1", "#e6e6e6",
     "#5c616b", "#ff5c7a", "#4dd0e1", "#f5f5f5", "#b2dfdb", "#ff79a8", "#80deea", "#ffffff"],
    {"syntax.function": {"fg": "#e0e0e0", "bold": True}, "diagnostic.warning": {"fg": "#e0e0e0", "underline": True}})
# One cone type or none: greys, told apart by lightness and attributes.
GREY = dict(bg="#121212", bg2="#0c0c0c", bg3="#1c1c1c", bg4="#2e2e2e", fg="#d0d0d0", fgBright="#f0f0f0",
            dim="#7a7a7a", border="#3a3a3a", selection="#3a3a3a", accent="#bdbdbd", accent2="#e0e0e0",
            statusBg="#2e2e2e", statusFg="#f0f0f0", statusActive="#5a5a5a", warnFg="#000000",
            error="#ffffff", warning="#d0d0d0", info="#a8a8a8", ok="#a8a8a8", match="#ffffff", directory="#e0e0e0",
            keyword="#ffffff", function="#e8e8e8", macro="#c8c8c8", type="#bdbdbd", string="#a8a8a8",
            escape="#ffffff", number="#c8c8c8", constant="#c8c8c8", comment="#707070", property="#b5b5b5",
            operator="#d0d0d0", punctuation="#909090", attribute="#b5b5b5", h1="#ffffff", h2="#e0e0e0", h3="#c8c8c8", link="#e0e0e0")
GREY_STYLES = {
    "syntax.keyword": {"fg": "$keyword", "bold": True},
    "syntax.function": {"fg": "$function", "underline": True},
    "syntax.type": {"fg": "$type", "bold": True},
    "syntax.string": {"fg": "$string", "italic": True},
    "syntax.comment": {"fg": "$comment", "italic": True, "dim": True},
    "diagnostic.error": {"fg": "$error", "bold": True, "reversed": True},
    "diagnostic.warning": {"fg": "$warning", "bold": True, "underline": True},
    "diagnostic.info": {"fg": "$info", "underline": True},
    "statusBar.warning": {"fg": "#000000", "bg": "#f0f0f0", "bold": True},
    "match": {"fg": "#ffffff", "bold": True, "underline": True},
    "list.selected": {"fg": "#ffffff", "bg": "$selection", "bold": True},
}
theme("colorblind-monochromacy", "Colorblind: Monochromacy", "dark",
      "One working cone type: near-greys with a faint blue tint, meaning carried by lightness, bold, italic and underline.",
      pal(**(GREY | dict(bg="#11131a", bg3="#1b1e27", bg4="#2c303c", selection="#343a4a", statusBg="#2c303c", accent="#b8c4dc"))),
      ["#1b1e27", "#e8e8e8", "#a8a8a8", "#d0d0d0", "#8a93a8", "#c0c0c0", "#b8c4dc", "#d0d0d0",
       "#5a5a5a", "#ffffff", "#c8c8c8", "#e8e8e8", "#aab4cc", "#dadada", "#d4dcec", "#ffffff"], GREY_STYLES)
theme("colorblind-achromatopsia", "Colorblind: Achromatopsia", "dark",
      "No colour at all: black, white and greys only; dim background for light sensitivity; meaning by lightness and attributes.",
      pal(**GREY),
      ["#1c1c1c", "#e8e8e8", "#a8a8a8", "#d0d0d0", "#8a8a8a", "#c0c0c0", "#b8b8b8", "#d0d0d0",
       "#5a5a5a", "#ffffff", "#c8c8c8", "#e8e8e8", "#aaaaaa", "#dadada", "#d4d4d4", "#ffffff"], GREY_STYLES)
print("ok")
