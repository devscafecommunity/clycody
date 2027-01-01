//! Colours, from the active theme (see `clycody-theme` and `docs/themes.md`).
//!
//! The functions below keep the drawing code simple: each one reads a token
//! of the theme installed on this thread with [`install`]. The UI thread
//! draws, so the app installs the theme there; tests get the built-in
//! `dark` theme unless they install another.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use clycody_syntax::Highlight;
use clycody_theme::{Icon, Icons, Theme, ThemeSet};
use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthStr;

/// Which glyph of each icon to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyphs {
    /// Nerd Font.
    Nerd,
    /// Any font.
    Unicode,
    /// No icons.
    Off,
}

impl Glyphs {
    fn of(self, icon: &Icon) -> &str {
        match self {
            Self::Nerd => &icon.nerd,
            Self::Unicode => &icon.unicode,
            Self::Off => "",
        }
    }
}

/// An icon ready to draw before a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnIcon {
    /// Glyph plus spacing, equally wide for every icon of the theme.
    pub text: String,
    /// Colour; `None` keeps the colour of the text.
    pub fg: Option<Color>,
}

/// A theme converted for drawing.
#[derive(Debug)]
pub struct Active {
    /// Theme id.
    pub id: String,
    styles: HashMap<String, Style>,
    ansi: [Option<Color>; 16],
    icons: Icons,
    glyphs: Glyphs,
    /// Columns of the widest icon.
    icon_width: usize,
    truecolor: bool,
}

fn convert_color(c: clycody_theme::Color, truecolor: bool) -> Color {
    match c {
        clycody_theme::Color::Default => Color::Reset,
        clycody_theme::Color::Indexed(i) => Color::Indexed(i),
        clycody_theme::Color::Rgb(r, g, b) if truecolor => Color::Rgb(r, g, b),
        clycody_theme::Color::Rgb(r, g, b) => Color::Indexed(clycody_theme::rgb_to_256(r, g, b)),
    }
}

fn convert(s: clycody_theme::Style, truecolor: bool) -> Style {
    let mut out = Style::default();
    if let Some(c) = s.fg {
        out = out.fg(convert_color(c, truecolor));
    }
    if let Some(c) = s.bg {
        out = out.bg(convert_color(c, truecolor));
    }
    for (flag, m) in [
        (s.bold, Modifier::BOLD),
        (s.dim, Modifier::DIM),
        (s.italic, Modifier::ITALIC),
        (s.underline, Modifier::UNDERLINED),
        (s.reversed, Modifier::REVERSED),
    ] {
        match flag {
            Some(true) => out = out.add_modifier(m),
            Some(false) => out = out.remove_modifier(m),
            None => {}
        }
    }
    out
}

impl Active {
    /// Converts `theme` (RGB becomes the nearest 256-colour without `truecolor`).
    pub fn new(theme: &Theme, truecolor: bool, glyphs: Glyphs) -> Self {
        let styles = clycody_theme::TOKENS
            .iter()
            .map(|(t, _)| ((*t).to_string(), convert(theme.style(t), truecolor)))
            .collect();
        Self {
            id: theme.id.clone(),
            styles,
            ansi: theme.ansi.map(|c| c.map(|c| convert_color(c, truecolor))),
            icon_width: theme
                .icons
                .iter()
                .map(|i| glyphs.of(i).width())
                .max()
                .unwrap_or(0),
            icons: theme.icons.clone(),
            glyphs,
            truecolor,
        }
    }

    fn draw(&self, icon: &Icon) -> Option<DrawnIcon> {
        let glyph = self.glyphs.of(icon);
        // Glyphs of non-"Mono" Nerd Fonts spill into the next cell, so there
        // is always a space.
        let space = self.icon_width.saturating_sub(glyph.width()) + 1;
        (!glyph.is_empty()).then(|| DrawnIcon {
            text: format!("{glyph}{}", " ".repeat(space)),
            fg: icon.fg.map(|c| convert_color(c, self.truecolor)),
        })
    }

    fn get(&self, token: &str) -> Style {
        self.styles.get(token).copied().unwrap_or_default()
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Active>>> = const { RefCell::new(None) };
}

/// Makes `theme` the one this thread draws with.
pub fn install(theme: &Theme, truecolor: bool, glyphs: Glyphs) {
    let active = Rc::new(Active::new(theme, truecolor, glyphs));
    ACTIVE.with(|a| *a.borrow_mut() = Some(active));
}

/// The theme this thread draws with.
pub fn active() -> Rc<Active> {
    ACTIVE.with(|a| {
        a.borrow_mut()
            .get_or_insert_with(|| {
                let (dark, _) = ThemeSet::builtin()
                    .resolve("dark")
                    .expect("the built-in dark theme resolves");
                Rc::new(Active::new(&dark, true, Glyphs::Unicode))
            })
            .clone()
    })
}

/// Style of any theme token.
pub fn token(name: &str) -> Style {
    active().get(name)
}

/// Terminal colour for ANSI index `i` (0–15) when the theme sets one.
pub fn ansi(i: u8) -> Option<Color> {
    active().ansi.get(usize::from(i)).copied().flatten()
}

/// Icon of a file, by its name.
pub fn file_icon(name: &str) -> Option<DrawnIcon> {
    let a = active();
    a.draw(a.icons.file(name))
}

/// Icon of a folder, by its name.
pub fn folder_icon(name: &str, open: bool) -> Option<DrawnIcon> {
    let a = active();
    a.draw(a.icons.folder(name, open))
}

/// Glyph and colour of a quick action. There is always one to click: with
/// icons off, the plain symbol.
pub fn action_icon(name: &str) -> (String, Option<Color>) {
    let a = active();
    let Some(icon) = a.icons.action(name) else {
        return ("•".into(), None);
    };
    let glyph = match a.glyphs.of(icon) {
        "" => icon.unicode.as_str(),
        glyph => glyph,
    };
    let fg = icon.fg.map(|c| convert_color(c, a.truecolor));
    (glyph.to_string(), fg)
}

/// Default text and background.
pub fn text() -> Style {
    token("editor")
}
/// Dimmed text (line numbers, hints).
pub fn dim() -> Style {
    token("editor.dim")
}
/// Current line number.
pub fn line_nr_active() -> Style {
    token("editor.lineNumber.active")
}
/// Selected text.
pub fn selection() -> Style {
    token("editor.selection")
}
/// Indentation guide.
pub fn indent_guide(active: bool) -> Style {
    token(if active {
        "editor.indentGuide.active"
    } else {
        "editor.indentGuide"
    })
}
/// A bracket with `depth` pairs around it; `paired`: it has the other one.
pub fn bracket(depth: usize, paired: bool) -> Style {
    const LEVELS: [&str; 3] = ["bracket.1", "bracket.2", "bracket.3"];
    token(if paired {
        LEVELS[depth % LEVELS.len()]
    } else {
        "bracket.unmatched"
    })
}
/// The pair at the cursor.
pub fn bracket_match() -> Style {
    token("bracket.match")
}
/// Mark of a connection that works.
pub fn link_up() -> Style {
    git_kind(clycody_git::Kind::Added)
}
/// Matches of the find bar.
pub fn find_match() -> Style {
    token("editor.findMatch")
}
/// Scrollbar track.
pub fn scrollbar() -> Style {
    token("scrollbar")
}
/// Scrollbar thumb.
pub fn scrollbar_thumb() -> Style {
    token("scrollbar.thumb")
}
/// Minimap text without a syntax colour.
pub fn minimap() -> Style {
    token("minimap")
}
/// Part of the minimap on screen.
pub fn minimap_viewport() -> Style {
    token("minimap.viewport")
}
/// Mark of a changed file.
pub fn git_kind(kind: clycody_git::Kind) -> Style {
    use clycody_git::Kind;
    token(match kind {
        Kind::Added | Kind::Untracked => "git.added",
        Kind::Modified | Kind::Renamed => "git.modified",
        Kind::Deleted | Kind::Conflict => "git.deleted",
    })
}
/// A line of a diff.
pub fn diff_line(line: &str) -> Style {
    match line.as_bytes().first() {
        Some(b'+') => token("git.added"),
        Some(b'-') => token("git.deleted"),
        Some(b'@') => token("git.hunk"),
        Some(b' ') => text(),
        _ => dim(),
    }
}
/// Pane chrome (tab strip background, borders).
pub fn chrome() -> Style {
    token("tabBar")
}
/// Active tab in the focused pane.
pub fn tab_active_focused() -> Style {
    token("tab.active.focused")
}
/// Active tab in an unfocused pane.
pub fn tab_active() -> Style {
    token("tab.active")
}
/// Inactive tab.
pub fn tab_inactive() -> Style {
    token("tab.inactive")
}
/// Divider / dock border.
pub fn border() -> Style {
    token("border")
}
/// Border of overlays.
pub fn border_active() -> Style {
    token("border.active")
}
/// Dock headers.
pub fn header() -> Style {
    token("panel.header")
}
/// Highlighted list row (explorer / palette).
pub fn list_selected(focused: bool) -> Style {
    if focused {
        token("list.selected")
    } else {
        token("list.selected.inactive")
    }
}
/// Directories in the explorer.
pub fn directory() -> Style {
    token("explorer.directory")
}
/// Fuzzy-match highlights.
pub fn matched() -> Style {
    token("match")
}
/// A border being dragged or just resized.
pub fn border_dragged() -> Style {
    token("border.dragged")
}
/// Background of the area a dragged tab would drop into.
pub fn drop_zone() -> Color {
    token("dropZone").bg.unwrap_or(Color::Indexed(24))
}
/// The "⋯" after a folded line.
pub fn fold_marker() -> Style {
    token("editor.foldMarker")
}
/// Status bar.
pub fn status() -> Style {
    token("statusBar")
}
/// Status bar warning message.
pub fn status_warn() -> Style {
    token("statusBar.warning")
}
/// A status-bar button whose panel is open.
pub fn status_item_active() -> Style {
    token("statusBar.item.active")
}
/// Palette box.
pub fn overlay() -> Style {
    token("overlay")
}
/// Background of overlays.
pub fn overlay_bg() -> Color {
    overlay().bg.unwrap_or(Color::Reset)
}
/// Settings search box.
pub fn search_box() -> Style {
    token("overlay.search")
}
/// Background of the settings search box.
pub fn search_bg() -> Color {
    search_box().bg.unwrap_or(Color::Reset)
}
/// A setting's value.
pub fn setting_value() -> Style {
    token("settings.value")
}
/// "Changed" dot of a setting.
pub fn modified_mark() -> Style {
    token("settings.modified")
}

/// Token of a syntax highlight.
pub fn syntax_token(h: Highlight) -> &'static str {
    match h {
        Highlight::Keyword => "syntax.keyword",
        Highlight::Function => "syntax.function",
        Highlight::Macro => "syntax.macro",
        Highlight::Type => "syntax.type",
        Highlight::String => "syntax.string",
        Highlight::Escape => "syntax.escape",
        Highlight::Number => "syntax.number",
        Highlight::Constant => "syntax.constant",
        Highlight::Builtin => "syntax.builtin",
        Highlight::Tag => "syntax.tag",
        Highlight::Comment => "syntax.comment",
        Highlight::Property => "syntax.property",
        Highlight::Label => "syntax.label",
        Highlight::Operator => "syntax.operator",
        Highlight::Punctuation => "syntax.punctuation",
        Highlight::Attribute => "syntax.attribute",
    }
}

/// Syntax colours.
pub fn syntax(h: Highlight) -> Style {
    token(syntax_token(h))
}

/// Colour of a diagnostic severity (icons, gutter marks).
pub fn severity(s: clycody_lsp::Severity) -> Style {
    token(match s {
        clycody_lsp::Severity::Error => "diagnostic.error",
        clycody_lsp::Severity::Warning => "diagnostic.warning",
        clycody_lsp::Severity::Info => "diagnostic.info",
        clycody_lsp::Severity::Hint => "diagnostic.hint",
    })
}

/// Underline for text covered by a diagnostic.
pub fn diagnostic(s: clycody_lsp::Severity) -> Style {
    let color = severity(s).fg.unwrap_or(Color::Red);
    let modifier = if s == clycody_lsp::Severity::Hint {
        Modifier::DIM
    } else {
        Modifier::UNDERLINED
    };
    Style::default()
        .add_modifier(modifier)
        .underline_color(color)
}
