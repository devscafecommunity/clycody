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
/// Palette box.
pub fn overlay() -> Style {
    Style::default()
        .fg(Color::Indexed(252))
        .bg(Color::Indexed(236))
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
