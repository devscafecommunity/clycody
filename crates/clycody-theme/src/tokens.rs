//! Tokens clycody draws with. Every built-in base theme (`dark`, `light`)
//! sets all of them, so a theme only needs the ones it changes.

/// `(token, what it colours)`, in the order of `docs/themes.md`.
pub const TOKENS: &[(&str, &str)] = &[
    // Editor
    (
        "editor",
        "Text and background of editors, the explorer and panels",
    ),
    ("editor.dim", "Line numbers, hints and other secondary text"),
    ("editor.lineNumber.active", "Line number of the cursor line"),
    (
        "editor.selection",
        "Selected text (usually only a background)",
    ),
    (
        "editor.findMatch",
        "Matches of the find bar, except the selected one",
    ),
    ("editor.foldMarker", "The … after a folded line"),
    ("editor.indentGuide", "Indentation guides"),
    (
        "editor.indentGuide.active",
        "Indentation guide of the block with the cursor",
    ),
    (
        "bracket.1",
        "Brackets of the first level, and every third one after it",
    ),
    ("bracket.2", "Brackets of the second level"),
    ("bracket.3", "Brackets of the third level"),
    (
        "bracket.match",
        "The pair of brackets at the cursor (on top of their colour)",
    ),
    ("bracket.unmatched", "Brackets without a pair"),
    // Tabs and borders
    ("tabBar", "Tab strip background and chrome"),
    ("tab.active", "Active tab of an unfocused group"),
    ("tab.active.focused", "Active tab of the focused group"),
    ("tab.inactive", "Other tabs"),
    ("border", "Split dividers and dock borders"),
    ("border.active", "Borders of overlays (palette, settings)"),
    ("border.dragged", "A border being dragged or just resized"),
    ("dropZone", "Area a dragged tab would land in (background)"),
    // Sliders
    ("scrollbar", "Scrollbar track (background)"),
    (
        "scrollbar.thumb",
        "The part of a scrollbar to drag (background)",
    ),
    ("minimap", "Text without a syntax colour in the minimap"),
    (
        "minimap.viewport",
        "Part of the minimap on screen (background)",
    ),
    // Lists and panels
    (
        "panel.header",
        "Headers of the explorer and the bottom panel",
    ),
    ("list.selected", "Selected row of a focused list"),
    (
        "list.selected.inactive",
        "Selected row of an unfocused list",
    ),
    ("explorer.directory", "Folders in the explorer"),
    ("match", "Characters matched by a search"),
    // Git
    ("git.added", "Added files and lines"),
    ("git.modified", "Modified and renamed files"),
    (
        "git.deleted",
        "Deleted files and lines, and merge conflicts",
    ),
    ("git.hunk", "Headings of the parts of a diff"),
    // Status bar
    ("statusBar", "Status bar"),
    ("statusBar.warning", "Warnings in the status bar"),
    (
        "statusBar.item.active",
        "Status bar button whose panel is open",
    ),
    // Overlays
    ("overlay", "Palette, settings window, hover and completion"),
    ("overlay.search", "Search box of the settings window"),
    ("settings.value", "Values in the settings window"),
    ("settings.modified", "The ● of a changed setting"),
    // Diagnostics
    (
        "diagnostic.error",
        "Errors (icons, gutter, underline colour)",
    ),
    ("diagnostic.warning", "Warnings"),
    ("diagnostic.info", "Information"),
    ("diagnostic.hint", "Hints"),
    // Syntax
    ("syntax.keyword", "Keywords"),
    ("syntax.function", "Functions and methods"),
    ("syntax.macro", "Macros"),
    ("syntax.type", "Types"),
    ("syntax.string", "Strings"),
    ("syntax.escape", "Escape sequences in strings"),
    ("syntax.number", "Numbers"),
    ("syntax.constant", "Constants and booleans"),
    ("syntax.builtin", "Built-in names"),
    ("syntax.tag", "Tags (HTML/JSX)"),
    ("syntax.comment", "Comments"),
    ("syntax.property", "Fields and properties"),
    ("syntax.label", "Labels and lifetimes"),
    ("syntax.operator", "Operators"),
    ("syntax.punctuation", "Brackets and punctuation"),
    ("syntax.attribute", "Attributes and decorators"),
    // Markdown preview
    ("markdown.heading", "Headings (level 4 and below)"),
    ("markdown.heading1", "Level 1 headings"),
    ("markdown.heading2", "Level 2 headings"),
    ("markdown.heading3", "Level 3 headings"),
    ("markdown.code", "Inline code"),
    ("markdown.codeBlock", "Code block background"),
    ("markdown.link", "Links"),
    ("markdown.marker", "Bullets, quote bars and rules"),
    ("markdown.alert.note", "> [!NOTE]"),
    ("markdown.alert.tip", "> [!TIP]"),
    ("markdown.alert.important", "> [!IMPORTANT]"),
    ("markdown.alert.warning", "> [!WARNING]"),
    ("markdown.alert.caution", "> [!CAUTION]"),
];
