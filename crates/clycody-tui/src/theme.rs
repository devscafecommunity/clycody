//! Colours. Backgrounds use the terminal default so user themes show through;
//! accents use the 256-colour palette for broad terminal support.

use clycody_syntax::Highlight;
use ratatui::style::{Color, Modifier, Style};

/// Default text.
pub fn text() -> Style {
    Style::default()
}
/// Dimmed text (line numbers, hints).
pub fn dim() -> Style {
    Style::default().fg(Color::Indexed(243))
}
/// Current line number.
pub fn line_nr_active() -> Style {
    Style::default().fg(Color::Indexed(252))
}
/// Selected text.
pub fn selection() -> Style {
    Style::default().bg(Color::Indexed(24))
}
/// Pane chrome (tab strip background, borders).
pub fn chrome() -> Style {
    Style::default()
        .fg(Color::Indexed(245))
        .bg(Color::Indexed(235))
}
/// Active tab in the focused pane.
pub fn tab_active_focused() -> Style {
    Style::default()
        .fg(Color::Indexed(255))
        .bg(Color::Indexed(238))
        .add_modifier(Modifier::BOLD)
}
/// Active tab in an unfocused pane.
pub fn tab_active() -> Style {
    Style::default()
        .fg(Color::Indexed(250))
        .bg(Color::Indexed(237))
}
/// Inactive tab.
pub fn tab_inactive() -> Style {
    Style::default()
        .fg(Color::Indexed(244))
        .bg(Color::Indexed(235))
}
/// Divider / dock border.
pub fn border() -> Style {
    Style::default().fg(Color::Indexed(238))
}
/// Border being dragged or of the focused area.
pub fn border_active() -> Style {
    Style::default().fg(Color::Indexed(39))
}
/// Dock headers.
pub fn header() -> Style {
    Style::default()
        .fg(Color::Indexed(248))
        .add_modifier(Modifier::BOLD)
}
/// Highlighted list row (explorer / palette).
pub fn list_selected(focused: bool) -> Style {
    if focused {
        Style::default()
            .bg(Color::Indexed(24))
            .fg(Color::Indexed(255))
    } else {
        Style::default().bg(Color::Indexed(237))
    }
}
/// Directories in the explorer.
pub fn directory() -> Style {
    Style::default().fg(Color::Indexed(110))
}
/// Fuzzy-match highlights.
pub fn matched() -> Style {
    Style::default()
        .fg(Color::Indexed(214))
        .add_modifier(Modifier::BOLD)
}
/// A border being dragged or just resized.
pub fn border_dragged() -> Style {
    Style::default()
        .fg(Color::Indexed(75))
        .add_modifier(Modifier::BOLD)
}
/// Background of the area a dragged tab would drop into.
pub const DROP_ZONE: Color = Color::Indexed(24);
/// The "⋯" after a folded line.
pub fn fold_marker() -> Style {
    Style::default()
        .fg(Color::Indexed(252))
        .bg(Color::Indexed(238))
}
/// Status bar.
pub fn status() -> Style {
    Style::default()
        .fg(Color::Indexed(255))
        .bg(Color::Indexed(25))
}
/// Status bar warning message.
pub fn status_warn() -> Style {
    Style::default()
        .fg(Color::Indexed(16))
        .bg(Color::Indexed(214))
}
/// A status-bar button whose panel is open.
pub fn status_item_active() -> Style {
    status().add_modifier(Modifier::BOLD).bg(Color::Indexed(31))
}
/// Background of overlays.
pub const OVERLAY_BG: Color = Color::Indexed(236);
/// Background of the settings search box.
pub const SEARCH_BG: Color = Color::Indexed(238);
/// Palette box.
pub fn overlay() -> Style {
    Style::default().fg(Color::Indexed(252)).bg(OVERLAY_BG)
}
/// Settings search box.
pub fn search_box() -> Style {
    Style::default().fg(Color::Indexed(255)).bg(SEARCH_BG)
}
/// A setting's value.
pub fn setting_value() -> Style {
    Style::default().fg(Color::Indexed(117))
}
/// "Changed" dot of a setting.
pub fn modified_mark() -> Style {
    Style::default().fg(Color::Indexed(214))
}

/// Syntax colours (256-colour palette, dark-terminal friendly).
pub fn syntax(h: Highlight) -> Style {
    let fg = |c| Style::default().fg(Color::Indexed(c));
    match h {
        Highlight::Keyword => fg(176),
        Highlight::Function => fg(222),
        Highlight::Macro => fg(80),
        Highlight::Type => fg(79),
        Highlight::String => fg(173),
        Highlight::Escape => fg(215),
        Highlight::Number => fg(151),
        Highlight::Constant | Highlight::Builtin | Highlight::Tag => fg(75),
        Highlight::Comment => fg(65).add_modifier(Modifier::ITALIC),
        Highlight::Property | Highlight::Label => fg(117),
        Highlight::Operator => fg(252),
        Highlight::Punctuation => fg(248),
        Highlight::Attribute => fg(180),
    }
}

/// Colour of a diagnostic severity (icons, gutter marks).
pub fn severity(s: clycody_lsp::Severity) -> Style {
    let c = match s {
        clycody_lsp::Severity::Error => 203,
        clycody_lsp::Severity::Warning => 214,
        clycody_lsp::Severity::Info => 75,
        clycody_lsp::Severity::Hint => 245,
    };
    Style::default().fg(Color::Indexed(c))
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
