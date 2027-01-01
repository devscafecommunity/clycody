//! Rendering: draws a prepared [`App`] into a ratatui frame.

use clycody_core::bracket::Bracket;
use clycody_core::indent::Guides;
use clycody_core::{CharRange, DocId, DocumentBuffer};
use clycody_layout::palette::Mode;
use clycody_layout::tree::Axis;
use clycody_layout::{DockSide, PaneId, PaneLayout, Rect, TabContent, TabId, TabSlot};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Widget};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Diag, Focus, PaletteAction, PaletteState};
use crate::arrange::Border;
use crate::bars::{Bar, Scrolls};
use crate::editor::{self, View};
use crate::find::{COUNT_WIDTH as FIND_COUNT, Field, Find};
use crate::list;
use crate::magic::MagicMode;
use crate::nav::{Hover, Panel, Place};
use crate::prompt::Prompt;
use crate::quick::{self, QUICK};
use crate::search_ui::{self, Area, Row};
use crate::theme::{self, DrawnIcon};

fn r(rect: Rect) -> ratatui::layout::Rect {
    ratatui::layout::Rect::new(rect.x, rect.y, rect.w, rect.h)
}

/// Draws the whole UI. Call [`App::prepare`] first with the same area.
pub fn render(f: &mut Frame<'_>, app: &App) {
    // The keys go to the layout while the magic key is on.
    let cursor = cursor_position(app).filter(|_| app.magic.is_none());
    draw(f.buffer_mut(), app);
    if let Some((x, y)) = cursor {
        f.set_cursor_position((x, y));
    }
}

/// Draws into a buffer (used by [`render`] and tests).
pub fn draw(buf: &mut Buffer, app: &App) {
    let fr = &app.frame;
    // The theme's background everywhere (a no-op for the terminal's own).
    let base = theme::text();
    if base.bg.is_some() || base.fg.is_some() {
        let a = fr.area;
        fill(buf, Rect::new(a.x, a.y, a.w, a.h), " ", base);
    }
    for pl in &fr.panes {
        draw_tab_bar(buf, app, pl);
        draw_editor(buf, app, pl);
    }
    let lit = app.highlighted_border();
    let border = |b: Border| {
        if lit == Some(b) {
            theme::border_dragged()
        } else {
            theme::border()
        }
    };
    for d in &fr.dividers {
        let sym = if d.axis == Axis::Vertical {
            "│"
        } else {
            "─"
        };
        fill(buf, d.rect, sym, border(Border::Divider(d.node)));
    }
    if let (Some(dock), Some(handle)) = (fr.left_dock, fr.left_handle) {
        fill(buf, handle, "│", border(Border::Dock(DockSide::Left)));
        draw_explorer(buf, app, dock);
    }
    if let (Some(dock), Some(handle)) = (fr.bottom_dock, fr.bottom_handle) {
        fill(buf, handle, "─", border(Border::Dock(DockSide::Bottom)));
        draw_panel(buf, app, dock);
    }
    for bar in app.bars() {
        draw_bar(buf, app, bar);
    }
    if let Some(d) = app.tab_drag.filter(|d| d.active) {
        draw_tab_drag(buf, app, &d);
    }
    draw_magic(buf, app);
    draw_status(buf, app);
    if let Some(h) = &app.hover {
        draw_hover(buf, h);
    }
    if let Some(c) = &app.completion {
        draw_completion(buf, c);
    }
    if let Some(p) = &app.palette {
        draw_palette(buf, p);
    }
    if let Some(p) = &app.prompt {
        draw_prompt(buf, p);
    }
    if app.settings_ui.is_some() {
        draw_settings(buf, app);
    }
}

/// The settings window.
fn draw_settings(buf: &mut Buffer, app: &App) {
    use crate::settings_ui::{SECTIONS, layout};
    let Some(st) = app.settings_ui.as_ref() else {
        return;
    };
    let l = layout(app.frame.area);
    if l.outer.w < 30 || l.outer.h < 12 {
        return;
    }
    let base = theme::overlay();
    fill(buf, l.outer, " ", base);
    Block::bordered()
        .title(" Settings ")
        .style(base)
        .border_style(theme::border_active())
        .render(r(l.outer), buf);
    let inner_right = l.outer.right() - 1;
    // Header: which file is edited.
    put(
        buf,
        l.outer.x + 2,
        l.outer.y + 1,
        l.tabs[0].x,
        "Saved to:",
        theme::dim().bg(theme::overlay_bg()),
    );
    for (rect, label, layer) in [
        (l.tabs[0], " User ", clycody_config::Layer::User),
        (l.tabs[1], " Workspace ", clycody_config::Layer::Project),
    ] {
        let style = if st.layer == layer {
            theme::list_selected(true).add_modifier(ratatui::style::Modifier::BOLD)
        } else {
            base
        };
        put(buf, rect.x, rect.y, rect.right(), label, style);
    }
    // Search box.
    let sy = l.search.y;
    fill(
        buf,
        Rect::new(l.search.x, sy, l.search.w, 1),
        " ",
        theme::search_box(),
    );
    let (text, style) = if st.query.is_empty() {
        (
            "🔍 Search settings and shortcuts",
            theme::search_box()
                .patch(theme::dim())
                .bg(theme::search_bg()),
        )
    } else {
        (st.query.as_str(), theme::search_box())
    };
    put(buf, l.search.x + 1, sy, l.search.right(), text, style);
    // Sections.
    for (i, name) in SECTIONS.iter().enumerate() {
        let y = l.sections.y + i as u16;
        if y >= l.sections.bottom() {
            break;
        }
        let style = if i == st.section && st.query.is_empty() {
            theme::list_selected(true)
        } else {
            base
        };
        fill(buf, Rect::new(l.sections.x, y, l.sections.w, 1), " ", style);
        put(buf, l.sections.x + 1, y, l.sections.right(), name, style);
    }
    fill(
        buf,
        Rect::new(l.sections.right(), l.sections.y, 1, l.sections.h),
        "│",
        theme::border().bg(theme::overlay_bg()),
    );
    // Rows.
    let rows = app.settings_rows();
    let views = app.settings_row_views(&rows);
    for (i, v) in views
        .iter()
        .enumerate()
        .skip(st.scroll)
        .take(l.list.h as usize)
    {
        let y = l.list.y + (i - st.scroll) as u16;
        if v.header {
            put(
                buf,
                l.list.x + 1,
                y,
                l.list.right(),
                &v.title,
                theme::header().bg(theme::overlay_bg()),
            );
            continue;
        }
        let selected = i == st.selected;
        let style = if selected {
            theme::list_selected(true)
        } else {
            base
        };
        fill(buf, Rect::new(l.list.x, y, l.list.w, 1), " ", style);
        let mark = if v.modified { "●" } else { " " };
        put(
            buf,
            l.list.x + 1,
            y,
            l.list.right(),
            mark,
            style.patch(theme::modified_mark()),
        );
        put(
            buf,
            l.list.x + 3,
            y,
            l.value_x.saturating_sub(1),
            &v.title,
            style,
        );
        let value = if selected && st.capture {
            "press keys…".to_string()
        } else if let (true, Some(edit)) = (selected, st.edit.as_ref()) {
            format!("{edit}▏")
        } else {
            v.value.clone()
        };
        let vstyle = if v.locked {
            style.patch(theme::dim())
        } else {
            style.patch(theme::setting_value())
        };
        put(buf, l.value_x, y, l.list.right(), &value, vstyle);
    }
    if views.is_empty() {
        put(
            buf,
            l.list.x + 2,
            l.list.y,
            l.list.right(),
            "No settings match.",
            theme::dim().bg(theme::overlay_bg()),
        );
    }
    // Detail and hints.
    fill(
        buf,
        Rect::new(l.outer.x + 1, l.detail.y - 1, l.outer.w - 2, 1),
        "─",
        theme::border().bg(theme::overlay_bg()),
    );
    for (i, line) in app
        .settings_detail(&rows)
        .iter()
        .enumerate()
        .take(l.detail.h as usize)
    {
        let style = if line.starts_with('⚠') {
            theme::status_warn()
        } else if i == 0 {
            base
        } else {
            theme::dim().bg(theme::overlay_bg())
        };
        put(
            buf,
            l.detail.x,
            l.detail.y + i as u16,
            inner_right,
            line,
            style,
        );
    }
    put(
        buf,
        l.hints.x,
        l.hints.y,
        inner_right,
        app.settings_hints(),
        theme::dim().bg(theme::overlay_bg()),
    );
}

fn fill(buf: &mut Buffer, rect: Rect, sym: &str, style: Style) {
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                // Styles add up: without this, italics below would stay.
                c.modifier = Modifier::empty();
                c.set_symbol(sym).set_style(style);
            }
        }
    }
}

fn put(buf: &mut Buffer, x: u16, y: u16, max_x: u16, text: &str, style: Style) -> u16 {
    if x >= max_x {
        return x;
    }
    let (nx, _) = buf.set_stringn(x, y, text, (max_x - x) as usize, style);
    nx
}

fn draw_tab_bar(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    buf.set_style(r(pl.tab_bar), theme::chrome());
    fill(buf, pl.tab_bar, " ", theme::chrome());
    for slot in &pl.tabs {
        let style = match (slot.active, pl.focused && app.focus == Focus::Editor) {
            (true, true) => theme::tab_active_focused(),
            (true, false) => theme::tab_active(),
            _ => theme::tab_inactive(),
        };
        put(
            buf,
            slot.rect.x,
            slot.rect.y,
            slot.rect.right(),
            &slot.label,
            style,
        );
        draw_tab_icon(buf, app, slot);
        let marker = if slot.label.contains('●') {
            theme::matched()
        } else {
            theme::dim()
        };
        if let Some(c) = buf.cell_mut((slot.close.x, slot.close.y)) {
            c.set_style(marker.bg(style.bg.unwrap_or_default()));
        }
    }
    for a in &pl.arrows {
        let (glyph, style) = match (a.right, a.more) {
            (false, true) => ("‹", theme::text()),
            (true, true) => ("›", theme::text()),
            (false, false) => ("‹", theme::border()),
            (true, false) => ("›", theme::border()),
        };
        let style = style.bg(theme::chrome().bg.unwrap_or_default());
        put(buf, a.rect.x, a.rect.y, a.rect.right(), glyph, style);
    }
}

/// Colours the icon at the start of a tab's label.
fn draw_tab_icon(buf: &mut Buffer, app: &App, slot: &TabSlot) {
    if app.preview_doc(slot.tab).is_some() {
        return;
    }
    let path = app
        .doc_of(slot.tab)
        .and_then(|d| app.docs.get(&d))
        .and_then(|b| b.path());
    let name = path.and_then(|p| p.file_name());
    let icon = name.and_then(|n| theme::file_icon(&n.to_string_lossy()));
    if let (Some(fg), true) = (icon.and_then(|i| i.fg), slot.rect.w > 1) {
        if let Some(c) = buf.cell_mut((slot.rect.x + 1, slot.rect.y)) {
            c.set_fg(fg);
        }
    }
}

/// Draws an icon and returns where the name goes. Selected rows keep their
/// own colour, which is the readable one on that background.
fn put_icon(
    buf: &mut Buffer,
    (x, y): (u16, u16),
    max_x: u16,
    icon: Option<DrawnIcon>,
    base: Style,
    selected: bool,
) -> u16 {
    let Some(icon) = icon else { return x };
    let style = match icon.fg {
        Some(fg) if !selected => base.fg(fg),
        _ => base,
    };
    put(buf, x, y, max_x, &icon.text, style)
}

fn draw_bar(buf: &mut Buffer, app: &App, bar: &Bar) {
    let rect = bar.rect;
    if let Some(map) = &bar.map {
        let rows = map.cells.chunks(rect.w.max(1) as usize);
        for (i, cells) in (0..rect.h).zip(rows) {
            let mut base = theme::text();
            if bar.on_thumb(i) {
                base = base.patch(theme::minimap_viewport());
            }
            for (x, (glyph, kind)) in (rect.x..).zip(cells) {
                let color = kind.map_or_else(theme::minimap, theme::syntax);
                let style = match color.fg {
                    Some(fg) => base.fg(fg),
                    None => base,
                };
                put(
                    buf,
                    x,
                    rect.y + i,
                    rect.right(),
                    glyph.encode_utf8(&mut [0; 4]),
                    style,
                );
            }
        }
        return;
    }
    let horizontal = bar.scrolls.sideways();
    fill(buf, rect, " ", theme::text().patch(theme::scrollbar()));
    let thumb = if horizontal {
        Rect::new(rect.x + bar.start, rect.y, bar.len, 1)
    } else {
        Rect::new(rect.x, rect.y + bar.start, 1, bar.len)
    };
    fill(buf, thumb, " ", theme::scrollbar_thumb());
    if let Scrolls::Lines(pane, tab) = bar.scrolls {
        draw_marks(buf, app, bar, pane, tab);
    }
}

/// Marks on an editor's scrollbar: where the matches and the problems are.
fn draw_marks(buf: &mut Buffer, app: &App, bar: &Bar, pane: PaneId, tab: TabId) {
    let Some((doc, text)) = app.doc_of(tab).and_then(|d| Some((d, app.docs.get(&d)?))) else {
        return;
    };
    let height = bar.rect.h as usize;
    let mut marks: Vec<Option<Style>> = vec![None; height];
    let at = |line: usize| (line * height / text.len_lines()).min(height - 1);
    if app.find.open && app.ws.focused() == pane {
        let color = theme::find_match().bg.unwrap_or_default();
        for m in &app.find.matches {
            marks[at(text.char_to_line(m.start))] = Some(Style::default().fg(color));
        }
    }
    // The worst problem of each row wins, and problems win over matches.
    let mut problems: Vec<&Diag> = app.diagnostics.get(&doc).into_iter().flatten().collect();
    problems.retain(|d| d.severity <= clycody_lsp::Severity::Warning);
    problems.sort_by_key(|d| std::cmp::Reverse(d.severity));
    for d in problems {
        marks[at(d.line)] = Some(theme::severity(d.severity));
    }
    for (y, mark) in (bar.rect.y..).zip(marks) {
        if let (Some(fg), Some(c)) = (mark.and_then(|m| m.fg), buf.cell_mut((bar.rect.x, y))) {
            c.set_symbol("■");
            c.set_fg(fg);
        }
    }
}

/// The find bar above the text.
fn draw_find(buf: &mut Buffer, f: &Find) {
    let rect = f.rect;
    let base = theme::overlay();
    fill(buf, rect, " ", base);
    let o = f.options;
    let mut x = rect.right();
    for (label, on) in [(" .* ", o.regex), (" W ", o.word), (" Aa ", o.case)] {
        x = x.saturating_sub(label.width() as u16).max(rect.x);
        let style = if on {
            theme::list_selected(true)
        } else {
            theme::dim().bg(theme::overlay_bg())
        };
        put(buf, x, rect.y, rect.right(), label, style);
    }
    let (count, style) = match (&f.error, f.current, f.matches.len()) {
        (Some(e), ..) => (e.clone(), theme::severity(clycody_lsp::Severity::Error)),
        (_, _, 0) if f.query.text().is_empty() => (String::new(), theme::dim()),
        (_, _, 0) => ("No matches".into(), theme::dim()),
        (_, Some(i), n) => (format!("{} of {n}", i + 1), theme::dim()),
        (_, None, n) => (format!("{n} matches"), theme::dim()),
    };
    let field = f.field_rect();
    let x = field.right() + 1;
    put(
        buf,
        x,
        rect.y,
        x + FIND_COUNT,
        &count,
        style.bg(theme::overlay_bg()),
    );
    put(buf, rect.x + 1, rect.y, field.x, "Find", base);
    let mut rows = vec![(&f.query, rect.y)];
    if rect.h > 1 {
        put(buf, rect.x + 1, rect.y + 1, field.x, "Replace", base);
        let hint = "Enter one · Alt+Enter all";
        let dim = theme::dim().bg(theme::overlay_bg());
        put(buf, x, rect.y + 1, rect.right(), hint, dim);
        rows.push((&f.replacement, rect.y + 1));
    }
    for (input, y) in rows {
        let area = Rect::new(field.x, y, field.w, 1);
        fill(buf, area, " ", theme::search_box());
        let (text, _) = input.window(field.w as usize);
        put(buf, area.x, y, area.right(), text, theme::search_box());
    }
}

fn draw_editor(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    let body = pl.body;
    if pl.focused && !app.find.rect.is_empty() {
        draw_find(buf, &app.find);
    }
    fill(buf, body, " ", theme::text());
    let Some(tab) = app.ws.pane(pl.pane).and_then(|p| p.active_tab()) else {
        draw_welcome(buf, body);
        return;
    };
    match tab.content {
        TabContent::Document(_) => {}
        TabContent::Preview(_) => return draw_preview(buf, app, tab.id, body),
        TabContent::Session(_) => return draw_session(buf, app, pl),
        TabContent::Agents => return draw_launcher(buf, app, pl),
        TabContent::Git => return draw_git(buf, app, pl),
        TabContent::Search => return draw_search(buf, app, pl),
        TabContent::Tunnels => return draw_tunnels(buf, app, pl),
        TabContent::Docker => return draw_docker(buf, app, pl),
        TabContent::Databases => return draw_databases(buf, app, pl),
    }
    draw_text(buf, app, tab.id, body, pl.focused);
}

/// The document edited in `tab`, in `body`.
fn draw_text(buf: &mut Buffer, app: &App, tab: clycody_layout::TabId, body: Rect, focused: bool) {
    let Some(doc) = app.doc_of(tab) else {
        return;
    };
    let (Some(text), Some(view)) = (app.docs.get(&doc), app.views.get(&tab)) else {
        return;
    };
    let gutter = editor::gutter_width(text.len_lines());
    let cursor_line = text.char_to_line(view.sel.head);
    let folds = app.folds(tab);
    let lines = visible_lines(
        app,
        tab,
        view.scroll_line,
        body.h as usize,
        text.len_lines(),
    );
    // Highlights for the visible lines only, one query per run of
    // consecutive lines (folds split them).
    let mut runs: Vec<(usize, Vec<Option<clycody_syntax::Highlight>>)> = Vec::new();
    if let Some(s) = app.syntax.get(&doc) {
        let mut i = 0;
        while i < lines.len() {
            let mut j = i;
            while j + 1 < lines.len() && lines[j + 1] == lines[j] + 1 {
                j += 1;
            }
            let first = text.line_to_char(lines[i]);
            let last = if lines[j] + 1 < text.len_lines() {
                text.line_to_char(lines[j] + 1)
            } else {
                text.len_chars()
            };
            runs.push((first, s.syntax.highlights(text.rope(), first..last)));
            i = j + 1;
        }
    }
    let diags = app.diagnostics.get(&doc).map_or(&[][..], Vec::as_slice);
    let shown = lines.first().zip(lines.last()).map(|(first, last)| {
        text.line_to_char(*first)..text.line_to_char(*last) + text.line_len(*last)
    });
    let chars = shown.clone().unwrap_or_default();
    let pair = app.bracket_pair(doc, view.sel);
    let found = match shown {
        Some(chars) if focused && app.find.open => app.find.visible(chars),
        _ => &[],
    };
    let hl = Highlights {
        runs: &runs,
        diags,
        found,
        brackets: app.colored_brackets(doc, chars),
        pair: pair.filter(|_| focused),
    };
    let guides = app.guides(doc);
    let visible = lines.first().zip(lines.last());
    let active = guides.zip(visible).filter(|_| focused);
    let active = active.and_then(|(g, (a, b))| g.active(cursor_line, *a..*b + 1));
    for (row, &line) in lines.iter().enumerate() {
        let y = body.y + row as u16;
        let nr = format!("{:>w$}   ", line + 1, w = gutter.saturating_sub(3) as usize);
        let nr_style = if line == cursor_line {
            theme::line_nr_active()
        } else {
            theme::dim()
        };
        put(buf, body.x, y, body.right(), &nr, nr_style);
        if let Some(sev) = diags
            .iter()
            .filter(|d| d.line == line)
            .map(|d| d.severity)
            .min()
        {
            let x = body.x + gutter.saturating_sub(3);
            put(buf, x, y, body.right(), "●", theme::severity(sev));
        }
        let region = folds.and_then(|f| f.region_at_line(line).map(|r| f.is_collapsed(r.id)));
        if let Some(collapsed) = region {
            let marker = if collapsed { "▸" } else { "▾" };
            put(
                buf,
                body.x + gutter - 2,
                y,
                body.right(),
                marker,
                theme::dim(),
            );
        }
        draw_line(
            buf,
            app,
            text,
            view,
            &hl,
            line,
            body.x + gutter,
            y,
            body.right(),
        );
        if let Some(g) = guides {
            let area = Rect::new(body.x + gutter, y, body.w.saturating_sub(gutter), 1);
            let active = active.as_ref().filter(|(_, l)| l.contains(&line));
            draw_guides(buf, area, view.scroll_col, &g, line, active.map(|a| a.0));
        }
        if region == Some(true) {
            // After the text, like VS Code's "⋯".
            let width = editor::display_col(&text.line_text(line), usize::MAX, app.cfg.tab_width);
            let x = (body.x + gutter) as usize + (width + 1).saturating_sub(view.scroll_col);
            if x < body.right() as usize {
                put(buf, x as u16, y, body.right(), "⋯", theme::fold_marker());
            }
        }
    }
}

/// Marks `rect` as a landing place, keeping what is drawn there.
fn tint(buf: &mut Buffer, rect: Rect) {
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_bg(theme::drop_zone());
            }
        }
    }
}

/// Outline of the tab the magic key acts on, or of where it would go.
fn draw_magic(buf: &mut Buffer, app: &App) {
    let (Some(m), Some(landing)) = (app.magic, app.magic_landing()) else {
        return;
    };
    let marked = match m.mode {
        MagicMode::Swap(with) => with,
        _ => m.tab,
    };
    let mut slots = app.frame.panes.iter().flat_map(|p| &p.tabs);
    if let Some(slot) = slots.find(|s| s.tab == marked) {
        tint(buf, slot.rect);
    }
    let zone = landing.zone;
    if landing.changes {
        tint(buf, zone);
    }
    if let Some((x, y)) = landing.caret {
        put(buf, x, y, x + 1, "▌", theme::border_dragged());
    }
    if zone.w < 4 || zone.h < 2 {
        return;
    }
    let title = app.magic_title(zone).unwrap_or_default();
    Block::bordered()
        .title(truncate(&format!(" {title} "), zone.w as usize - 2))
        .border_style(theme::border_dragged())
        .title_style(theme::border_dragged())
        .render(r(zone), buf);
}

/// Drop zone of a dragged tab, and its title at the pointer.
fn draw_tab_drag(buf: &mut Buffer, app: &App, d: &crate::arrange::TabDrag) {
    if let Some((target, rect)) = d.drop {
        match target {
            crate::arrange::DropTarget::Into { .. } if rect.w == 1 && rect.h == 1 => {
                put(
                    buf,
                    rect.x,
                    rect.y,
                    rect.right(),
                    "▌",
                    theme::border_dragged(),
                );
            }
            _ => {
                tint(buf, rect);
            }
        }
    }
    let title = app
        .ws
        .tabs()
        .find(|(_, t)| t.id == d.tab)
        .map(|(_, t)| {
            let title = app.tab_info(t.content).title;
            format!(" {title} ")
        })
        .unwrap_or_default();
    let (x, y) = d.at;
    let area = app.frame.area;
    put(
        buf,
        (x + 1).min(area.right().saturating_sub(1)),
        y,
        area.right(),
        &title,
        theme::tab_active_focused(),
    );
}

fn draw_preview(buf: &mut Buffer, app: &App, tab: clycody_layout::TabId, body: Rect) {
    let Some(p) = app.previews.get(&tab) else {
        return;
    };
    let Some(r) = p.rendered() else {
        return;
    };
    for (row, line) in r
        .lines
        .iter()
        .skip(p.scroll)
        .take(body.h as usize)
        .enumerate()
    {
        let y = body.y + row as u16;
        if let Some(fill_style) = line.fill {
            fill(
                buf,
                Rect::new(body.x + 1, y, body.w.saturating_sub(2), 1),
                " ",
                fill_style,
            );
        }
        let mut x = body.x + 1;
        let mut hidden = p.col;
        for (text, style) in &line.spans {
            let shown = crate::preview::skip_cells(text, hidden);
            hidden = hidden.saturating_sub(text.width());
            x = put(buf, x, y, body.right().saturating_sub(1), &shown, *style);
        }
        if let Some(code) = r.code.iter().find(|c| c.row == p.scroll + row) {
            let (left, right) = (body.x + 1, body.right().saturating_sub(1));
            let bg = line.fill.unwrap_or_default();
            let name = format!("{}{}", " ".repeat(code.indent + 1), code.lang);
            let name = crate::preview::skip_cells(&name, p.col);
            // Only the name: what is before it may be the bar of a quote.
            let blank = name.width() - name.trim_start().width();
            put(
                buf,
                left + blank as u16,
                y,
                right,
                name.trim_start(),
                bg.patch(theme::dim()),
            );
            let at = crate::preview::copy_cells(body.w.saturating_sub(2)).start as u16;
            put(
                buf,
                left + at,
                y,
                right,
                crate::preview::COPY,
                theme::tab_active(),
            );
        }
        let selected = p
            .sel
            .and_then(|s| crate::preview::selected_cells(s, p.scroll + row));
        if let Some((a, b)) = selected {
            // Up to the text's end, plus one cell to show a selected line break.
            let text_end = x.saturating_sub(body.x + 1) as usize + 1;
            let (a, end) = (
                a.saturating_sub(p.col),
                b.saturating_sub(p.col).min(text_end),
            );
            let last = body.right().saturating_sub(1);
            for cx in a..end {
                let cell_x = body.x as usize + 1 + cx;
                if cell_x >= last as usize {
                    break;
                }
                if let Some(c) = buf.cell_mut((cell_x as u16, y)) {
                    c.set_style(theme::selection());
                }
            }
        }
    }
}

/// Indentation guides of `line`, drawn in `row` over its leading blanks.
fn draw_guides(
    buf: &mut Buffer,
    row: Rect,
    scroll_col: usize,
    guides: &Guides<'_>,
    line: usize,
    active: Option<usize>,
) {
    for col in (0..guides.extent(line)).step_by(guides.step) {
        let Some(x) = col.checked_sub(scroll_col).map(|d| row.x as usize + d) else {
            continue;
        };
        if x >= row.right() as usize {
            break;
        }
        if let Some(c) = buf
            .cell_mut((x as u16, row.y))
            .filter(|c| c.symbol() == " ")
        {
            // Only the line itself: the background may be a selection.
            let fg = theme::indent_guide(active == Some(col)).fg;
            c.set_symbol("│").set_fg(fg.unwrap_or_default());
        }
    }
}

/// Document lines shown from `first`, skipping folded ones.
fn visible_lines(
    app: &App,
    tab: clycody_layout::TabId,
    first: usize,
    count: usize,
    total: usize,
) -> Vec<usize> {
    match app.folds(tab) {
        Some(f) => f.visible_lines(first, count, total),
        None => (first..total).take(count).collect(),
    }
}

/// Highlight kinds for runs of chars (`(first char, kinds)`), plus diagnostics.
struct Highlights<'a> {
    runs: &'a [(usize, Vec<Option<clycody_syntax::Highlight>>)],
    diags: &'a [crate::app::Diag],
    /// Find matches on screen.
    found: &'a [CharRange],
    /// Brackets on screen.
    brackets: &'a [Bracket],
    /// The pair at the cursor.
    pair: Option<[usize; 2]>,
}

impl Highlights<'_> {
    fn is_found(&self, pos: usize) -> bool {
        let i = self.found.partition_point(|m| m.end <= pos);
        self.found.get(i).is_some_and(|m| m.start <= pos)
    }

    fn style(&self, pos: usize) -> Style {
        let base = self
            .runs
            .iter()
            .find_map(|(first, kinds)| pos.checked_sub(*first).and_then(|i| kinds.get(i)))
            .copied()
            .flatten()
            .map_or_else(theme::text, theme::syntax);
        let base = match self.brackets.binary_search_by_key(&pos, |b| b.pos) {
            Ok(i) => {
                let b = self.brackets[i];
                base.patch(theme::bracket(b.depth, b.partner.is_some()))
            }
            Err(_) => base,
        };
        let base = match self.pair {
            Some(pair) if pair.contains(&pos) => base.patch(theme::bracket_match()),
            _ => base,
        };
        // Empty ranges still underline the char they start at.
        let sev = self
            .diags
            .iter()
            .filter(|d| {
                (d.range.start <= pos && pos < d.range.end)
                    || (d.range.is_empty() && d.range.start == pos)
            })
            .map(|d| d.severity)
            .min();
        match sev {
            Some(s) => base.patch(theme::diagnostic(s)),
            None => base,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_line(
    buf: &mut Buffer,
    app: &App,
    text: &DocumentBuffer,
    view: &View,
    hl: &Highlights<'_>,
    line: usize,
    x0: u16,
    y: u16,
    max_x: u16,
) {
    let tab_w = app.cfg.tab_width;
    let sel = view.sel.range();
    let start = text.line_to_char(line);
    let content = text.line_text(line);
    let mut d = 0usize;
    let mut last_x = x0;
    for (i, c) in content.chars().enumerate() {
        let w = editor::char_width(c, d, tab_w);
        let style = hl.style(start + i);
        let style = if !sel.is_empty() && (sel.start..sel.end).contains(&(start + i)) {
            style.patch(theme::selection())
        } else if hl.is_found(start + i) {
            style.patch(theme::find_match())
        } else {
            style
        };
        if d >= view.scroll_col {
            let x = x0 as usize + d - view.scroll_col;
            if x + w > max_x as usize {
                break;
            }
            let sym: String = if c == '\t' {
                " ".repeat(w)
            } else if c.is_control() {
                "·".into()
            } else {
                c.to_string()
            };
            last_x = put(buf, x as u16, y, max_x, &sym, style);
        } else if d + w > view.scroll_col {
            // Wide char cut by the left edge.
            let visible = d + w - view.scroll_col;
            last_x = put(buf, x0, y, max_x, &" ".repeat(visible), style);
        }
        d += w;
    }
    // Selected newline: one highlighted cell after the text.
    let eol = start + content.chars().count();
    if !sel.is_empty()
        && sel.start <= eol
        && eol < sel.end
        && line + 1 < text.len_lines()
        && d >= view.scroll_col
    {
        let x = (x0 as usize + d - view.scroll_col).max(last_x as usize);
        if x < max_x as usize {
            put(buf, x as u16, y, max_x, " ", theme::selection());
        }
    }
}

fn draw_welcome(buf: &mut Buffer, body: Rect) {
    let lines = [
        ("clycody", theme::header()),
        ("", theme::dim()),
        ("Ctrl+P            Go to file", theme::dim()),
        ("Ctrl+Shift+P, F1  Commands", theme::dim()),
        ("Ctrl+B            Toggle explorer", theme::dim()),
        ("Ctrl+\\            Split editor", theme::dim()),
        ("Ctrl+Q            Quit", theme::dim()),
    ];
    let top = body.y + body.h.saturating_sub(lines.len() as u16) / 2;
    for (i, (t, style)) in lines.iter().enumerate() {
        let y = top + i as u16;
        if y >= body.bottom() {
            break;
        }
        let x = body.x + body.w.saturating_sub(34) / 2;
        put(buf, x, y, body.right(), t, *style);
    }
}

fn draw_explorer(buf: &mut Buffer, app: &App, dock: Rect) {
    fill(buf, dock, " ", theme::text());
    let root = app.root.file_name().map_or_else(
        || app.root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let x = put(
        buf,
        dock.x + 1,
        dock.y,
        dock.right(),
        "EXPLORER  ",
        theme::header(),
    );
    put(
        buf,
        x,
        dock.y,
        dock.right(),
        &root.to_uppercase(),
        theme::dim(),
    );
    let focused = app.focus == Focus::Explorer && app.palette.is_none();
    let e = &app.explorer;
    for row in 0..dock.h.saturating_sub(1) {
        let idx = e.scroll + row as usize;
        let Some(n) = e.rows.get(idx) else { break };
        let y = dock.y + 1 + row;
        let selected = idx == e.selected;
        let base = if selected {
            theme::list_selected(focused)
        } else {
            theme::text()
        };
        if selected {
            fill(buf, Rect::new(dock.x, y, dock.w, 1), " ", base);
        }
        let arrow = match (n.is_dir, n.expanded) {
            (true, true) => "▾ ",
            (true, false) => "▸ ",
            _ => "  ",
        };
        let x = put(
            buf,
            dock.x + 1 + (n.depth as u16 * 2).min(dock.w),
            y,
            dock.right(),
            arrow,
            base,
        );
        let icon = if n.is_dir {
            theme::folder_icon(&n.name, n.expanded)
        } else {
            theme::file_icon(&n.name)
        };
        let x = put_icon(buf, (x, y), dock.right(), icon, base, selected);
        let style = match (selected, n.ignored, n.is_dir) {
            (true, ..) => base,
            (_, true, _) => theme::dim(),
            (.., true) => theme::directory(),
            _ => base,
        };
        put(buf, x, y, dock.right(), &n.name, style);
    }
}

fn severity_icon(s: clycody_lsp::Severity) -> &'static str {
    match s {
        clycody_lsp::Severity::Error => "✖",
        clycody_lsp::Severity::Warning => "⚠",
        clycody_lsp::Severity::Info => "ℹ",
        clycody_lsp::Severity::Hint => "·",
    }
}

fn draw_panel(buf: &mut Buffer, app: &App, dock: Rect) {
    fill(buf, dock, " ", theme::text());
    for (panel, rect, label) in &app.panel.tabs {
        let style = if *panel == app.panel.active {
            theme::header()
        } else {
            theme::dim()
        };
        put(buf, rect.x, rect.y, rect.right(), label, style);
    }
    let (selected, len) = app.panel_position();
    if len == 0 && dock.h > 1 {
        let msg = match app.lsp_status() {
            Some(s) => format!("No problems detected ({s})."),
            None => "No problems detected.".to_string(),
        };
        put(
            buf,
            dock.x + 1,
            dock.y + 1,
            dock.right(),
            &msg,
            theme::dim(),
        );
        return;
    }
    let focused = app.focus == Focus::Panel && app.palette.is_none();
    let problems = app.problems();
    let rows = dock.h.saturating_sub(1) as usize;
    for (y, row) in (dock.y + 1..).zip((app.panel.scroll..len).take(rows)) {
        let line = Rect::new(dock.x, y, dock.w, 1);
        let base = if row == selected {
            theme::list_selected(focused)
        } else {
            theme::text()
        };
        fill(buf, line, " ", base);
        match app.panel.active {
            Panel::Problems => draw_problem(buf, app, line, base, &problems[row]),
            Panel::Places => draw_place(buf, app, line, base, &app.places.rows[row]),
        }
    }
}

fn term_color(c: clycody_term::Color) -> Option<ratatui::style::Color> {
    use ratatui::style::Color as C;
    match c {
        clycody_term::Color::Default => None,
        clycody_term::Color::Indexed(i) if i < 16 => Some(theme::ansi(i).unwrap_or(C::Indexed(i))),
        clycody_term::Color::Indexed(i) => Some(C::Indexed(i)),
        clycody_term::Color::Rgb(r, g, b) => Some(C::Rgb(r, g, b)),
    }
}

/// The screen of a terminal or agent.
fn draw_session(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    use ratatui::style::Modifier;
    let area = pl.body;
    let Some(s) = app.session_in(pl.pane).filter(|_| !area.is_empty()) else {
        return;
    };
    let sel = s.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    let selected = |r: u16, c: u16| sel.is_some_and(|(a, b)| (r, c) >= a && (r, c) <= b && a != b);
    for r in 0..area.h {
        for c in 0..area.w {
            let Some(cell) = s.emu.cell(r, c) else {
                continue;
            };
            if cell.continuation {
                continue;
            }
            let mut style = Style::default();
            if let Some(fg) = term_color(cell.fg) {
                style = style.fg(fg);
            }
            if let Some(bg) = term_color(cell.bg) {
                style = style.bg(bg);
            }
            let mut m = Modifier::empty();
            m.set(Modifier::BOLD, cell.bold);
            m.set(Modifier::DIM, cell.dim);
            m.set(Modifier::ITALIC, cell.italic);
            m.set(Modifier::UNDERLINED, cell.underline);
            m.set(Modifier::REVERSED, cell.inverse);
            style = style.add_modifier(m);
            if selected(r, c) {
                style = style.patch(theme::selection());
            }
            if let Some(b) = buf.cell_mut((area.x + c, area.y + r)) {
                b.set_symbol(if cell.text.is_empty() {
                    " "
                } else {
                    &cell.text
                });
                b.set_style(style);
            }
        }
    }
    if s.emu.scrollback() > 0 {
        let tag = format!(" ↑ {} lines back ", s.emu.scrollback());
        let x = area.right().saturating_sub(tag.width() as u16 + 1);
        put(buf, x, area.y, area.right(), &tag, theme::status_warn());
    }
    if let Some(why) = &s.exited {
        let msg = format!(" Process {why}. Enter closes it. ");
        let y = area.bottom() - 1;
        fill(buf, Rect::new(area.x, y, area.w, 1), " ", theme::status());
        put(buf, area.x, y, area.right(), &msg, theme::status());
    }
}

/// Agents that can be started.
fn draw_launcher(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    let area = pl.body;
    put(
        buf,
        area.x + 1,
        area.y,
        area.right(),
        "Start an agent in this tab (it runs in the workspace folder):",
        theme::dim(),
    );
    let focused = pl.focused && app.focus == Focus::Editor;
    for (i, e) in crate::sessions::agent_entries().iter().enumerate() {
        let Some(rect) = crate::sessions::launcher_row(area, i) else {
            break;
        };
        let base = if i == app.terms.launcher {
            theme::list_selected(focused)
        } else {
            theme::text()
        };
        fill(buf, rect, " ", base);
        let x = put(buf, rect.x + 2, rect.y, rect.right(), e.title, base);
        let detail = if e.installed {
            format!("  {}", e.command)
        } else {
            format!("  not installed ({} not on PATH)", e.command)
        };
        put(
            buf,
            x,
            rect.y,
            rect.right(),
            &detail,
            theme::dim().patch(bg_of(base)),
        );
    }
}

/// Changed files and the selected one's diff.
fn draw_git(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    use crate::git_ui::{self, CHECKBOX, Row};
    let (g, l) = (&app.git, git_ui::layout(pl.body));
    let say = |buf: &mut Buffer, text: &str| {
        put(
            buf,
            l.list.x + 1,
            l.list.y,
            pl.body.right(),
            text,
            theme::dim(),
        );
    };
    let Some(status) = &g.status else {
        let text = match &g.error {
            Some(e) => e.as_str(),
            None if g.loaded => "This folder is not in a Git repository (`git init` makes one).",
            None => "Reading the repository…",
        };
        return say(buf, text);
    };
    let mut branch = format!("± {}", status.branch);
    for (n, arrow) in [(status.ahead, '↑'), (status.behind, '↓')] {
        if n > 0 {
            branch.push_str(&format!("  {arrow}{n}"));
        }
    }
    let buttons = git_ui::buttons(l.top);
    let max = buttons.first().map_or(l.top.right(), |b| b.1.x);
    put(buf, l.top.x + 1, l.top.y, max, &branch, theme::header());
    for (_, rect, label) in buttons {
        put(
            buf,
            rect.x,
            rect.y,
            rect.right(),
            label,
            theme::tab_active(),
        );
    }
    if g.rows.is_empty() {
        return say(buf, "No changes: everything is committed.");
    }
    let line = if l.line.w == 1 { "│" } else { "─" };
    fill(buf, l.line, line, theme::border());

    let focused = app.git_has_keys() && app.palette.is_none();
    for (y, i) in (l.list.y..l.list.bottom()).zip(g.scroll..g.rows.len()) {
        let rect = Rect::new(l.list.x, y, l.list.w, 1);
        let (selected, max) = (i == g.selected, rect.right());
        let base = if selected {
            theme::list_selected(focused)
        } else {
            theme::text()
        };
        fill(buf, rect, " ", base);
        let on = |style: Style| if selected { base } else { style };
        let (staged, text_x) = match g.rows[i] {
            Row::Group(staged, n) => {
                let name = if staged { "STAGED" } else { "CHANGES" };
                let text = format!("{name} {n}");
                put(buf, rect.x + CHECKBOX, y, max, &text, on(theme::header()));
                (staged, rect.x)
            }
            Row::File(f, staged) => {
                let file = &status.files[f];
                if let Some(kind) = git_ui::kind_in(file, staged) {
                    let mark = kind.letter().to_string();
                    let style = on(theme::git_kind(kind));
                    put(buf, rect.x + CHECKBOX + 1, y, max, &mark, style);
                }
                // The name first: folders are what a narrow list can lose.
                let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                let x = put(buf, rect.x + CHECKBOX + 3, y, max, name, base);
                put(buf, x + 1, y, max, dir, on(theme::dim()));
                (staged, rect.x + 1)
            }
        };
        let check = if staged { "[x]" } else { "[ ]" };
        put(buf, text_x, y, max, check, on(theme::dim()));
    }

    if let Some((_, lines)) = &g.diff {
        for (y, text) in (l.diff.y..l.diff.bottom()).zip(lines.iter().skip(g.diff_scroll)) {
            put(
                buf,
                l.diff.x,
                y,
                l.diff.right(),
                text,
                theme::diff_line(text),
            );
        }
    }
    let keys = "Space stage · A all · U unstage all · C commit · Enter open · PgUp/PgDn diff";
    put(
        buf,
        l.hint.x + 1,
        l.hint.y,
        l.hint.right(),
        keys,
        theme::dim(),
    );
}

fn draw_problem(buf: &mut Buffer, app: &App, line: Rect, base: Style, problem: &(DocId, &Diag)) {
    let (doc, d) = problem;
    let dim = theme::dim().patch(bg_of(base));
    let icon_style = theme::severity(d.severity).patch(bg_of(base));
    let icon = severity_icon(d.severity);
    let x = put(buf, line.x + 1, line.y, line.right(), icon, icon_style);
    let loc = format!(" {}:{}:{}  ", app.display_path(*doc), d.line + 1, d.col + 1);
    let x = put(buf, x, line.y, line.right(), &loc, dim);
    let msg = d.message.lines().next().unwrap_or_default();
    let x = put(buf, x, line.y, line.right(), msg, base);
    let origin: Vec<&str> = [&d.source, &d.code]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    if !origin.is_empty() {
        put(
            buf,
            x + 1,
            line.y,
            line.right(),
            &format!("[{}]", origin.join(" ")),
            dim,
        );
    }
}

fn draw_tunnels(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    use crate::tunnels::{self, Link, Row};
    let (t, l) = (&app.tunnels, list::layout(pl.body));
    let buttons = list::buttons(l.top, &tunnels::BUTTONS);
    let max = buttons.first().map_or(l.top.right(), |b| b.1.x);
    put(
        buf,
        l.top.x + 1,
        l.top.y,
        max,
        "⇄ Servers and tunnels",
        theme::header(),
    );
    for (_, r, label) in buttons {
        put(buf, r.x, r.y, r.right(), label, theme::tab_active());
    }
    let focused = app.tab_has_keys(TabContent::Tunnels) && app.palette.is_none();
    for (y, i) in (l.list.y..l.list.bottom()).zip(t.pos.scroll..t.rows.len()) {
        let line = Rect::new(l.list.x, y, l.list.w, 1);
        let selected = i == t.pos.selected && !matches!(t.rows[i], Row::Title(_));
        let base = match selected {
            true => theme::list_selected(focused),
            false => theme::text(),
        };
        fill(buf, line, " ", base);
        let on = |style: Style| style.patch(bg_of(base));
        let (x, max) = (line.x + 1, line.right());
        match t.rows[i] {
            Row::Title(title) => drop(put(buf, x, y, max, title, theme::header())),
            Row::Server(n) => {
                let h = &t.servers[n];
                let x = put(buf, x + 2, y, max, &h.name, base);
                put(buf, x + 2, y, max, &h.address, on(theme::dim()));
            }
            Row::Tunnel(n) => {
                let tunnel = &t.saved[n];
                let (mark, style, state) = match app.link(tunnel) {
                    Link::Off => ("○", theme::dim(), String::new()),
                    Link::Connecting => ("◌", theme::matched(), "connecting…".into()),
                    Link::Up => ("●", theme::link_up(), "connected".into()),
                    Link::Failed(why) => ("✖", theme::severity(clycody_lsp::Severity::Error), why),
                };
                let what = tunnel.forward.as_ref().map(|f| f.describe());
                let x = put(buf, x, y, max, mark, on(style));
                let x = put(buf, x + 1, y, max, &what.unwrap_or_default(), base);
                let x = put(buf, x + 2, y, max, &tunnel.host, on(theme::dim()));
                put(buf, x + 2, y, max, &state, on(style));
            }
        }
    }
    if t.servers.is_empty() && l.list.h > 1 {
        let text = "None in ~/.ssh/config. A adds one.";
        put(
            buf,
            l.list.x + 3,
            l.list.y + 1,
            l.list.right(),
            text,
            theme::dim(),
        );
    }
    let keys = match t.rows.get(t.pos.selected) {
        Some(Row::Tunnel(_)) => {
            "Enter connect or disconnect · T terminal · N new tunnel · X forget"
        }
        _ => "Enter terminal · N new tunnel · A add server · X forget",
    };
    put(
        buf,
        l.hint.x + 1,
        l.hint.y,
        l.hint.right(),
        keys,
        theme::dim(),
    );
}

fn draw_docker(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    use crate::docker_ui::{BUTTONS, Row};
    let (d, l) = (&app.docker, list::layout(pl.body));
    let buttons = list::buttons(l.top, &BUTTONS);
    let max = buttons.first().map_or(l.top.right(), |b| b.1.x);
    put(buf, l.top.x + 1, l.top.y, max, "▣ Docker", theme::header());
    for (_, r, label) in buttons {
        put(buf, r.x, r.y, r.right(), label, theme::tab_active());
    }
    let (x, right) = (l.list.x + 1, l.list.right());
    let message = match &d.error {
        Some(e) => Some(e.as_str()),
        None if !d.loaded => Some("Asking Docker…"),
        None => None,
    };
    if let Some(text) = message {
        put(buf, x, l.list.y, right, text, theme::dim());
        return;
    }
    // Names in one column, as wide as needed but not more than half.
    let names = d.all.containers.iter().map(|c| c.name.width());
    let column = names.max().unwrap_or(0).min(l.list.w as usize / 2) as u16;
    let focused = app.tab_has_keys(TabContent::Docker) && app.palette.is_none();
    for (y, i) in (l.list.y..l.list.bottom()).zip(d.pos.scroll..d.rows.len()) {
        let selected = i == d.pos.selected && !matches!(d.rows[i], Row::Title(..));
        let base = match selected {
            true => theme::list_selected(focused),
            false => theme::text(),
        };
        fill(buf, Rect::new(l.list.x, y, l.list.w, 1), " ", base);
        let on = |style: Style| style.patch(bg_of(base));
        let dim = on(theme::dim());
        match &d.rows[i] {
            Row::Title(title, n) => {
                let text = format!("{title} {n}");
                put(buf, x, y, right, &text, theme::header());
            }
            Row::Project(name) => {
                put(
                    buf,
                    x + 1,
                    y,
                    right,
                    name,
                    base.add_modifier(Modifier::BOLD),
                );
            }
            Row::Container(n) => {
                let c = &d.all.containers[*n];
                let (mark, style) = match c.running {
                    true => ("●", theme::link_up()),
                    false => ("○", theme::dim()),
                };
                let x = x + if c.project.is_empty() { 1 } else { 3 };
                put(buf, x, y, right, mark, on(style));
                let end = x + 2 + column;
                put(buf, x + 2, y, end.min(right), &c.name, base);
                let busy = d.busy.get(&c.id).map(|v| v.doing());
                let (status, style) = match busy {
                    Some(doing) => (doing, on(theme::matched())),
                    None => (c.status.as_str(), dim),
                };
                let x = put(buf, end + 2, y, right, status, style);
                let x = put(buf, x + 2, y, right, &c.ports, base);
                put(buf, x + 2, y, right, &c.image, dim);
            }
            Row::Image(n) => {
                let image = &d.all.images[*n];
                let x = put(buf, x + 3, y, right, &image.name, base);
                put(buf, x + 2, y, right, &image.size, dim);
            }
            Row::Volume(n) => drop(put(buf, x + 3, y, right, &d.all.volumes[*n], base)),
        }
    }
    let keys = match d.rows.get(d.pos.selected) {
        Some(Row::Image(_) | Row::Volume(_)) => "X remove · U compose up",
        Some(Row::Project(_)) => "S start or stop all · R restart all · U compose up",
        _ => "Enter log · S start or stop · R restart · T shell · X remove · U compose up",
    };
    put(
        buf,
        l.hint.x + 1,
        l.hint.y,
        l.hint.right(),
        keys,
        theme::dim(),
    );
}

fn draw_databases(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    use crate::db_ui::{Area, BUTTONS, Link, Row, Source};
    let (d, l) = (&app.db, app.db.layout(pl.body));
    let buttons = list::buttons(l.top, &BUTTONS);
    let max = buttons.first().map_or(l.top.right(), |b| b.1.x);
    put(
        buf,
        l.top.x + 1,
        l.top.y,
        max,
        "≡ Databases",
        theme::header(),
    );
    for (_, r, label) in buttons {
        put(buf, r.x, r.y, r.right(), label, theme::tab_active());
    }
    fill(buf, l.line, "│", theme::border());
    let keys = app.tab_has_keys(TabContent::Databases) && app.palette.is_none();
    let (x, right) = (l.list.x + 1, l.list.right());
    for (y, i) in (l.list.y..l.list.bottom()).zip(d.pos.scroll..d.rows.len()) {
        let selected = i == d.pos.selected;
        let base = match selected {
            true => theme::list_selected(keys && d.area == Area::List),
            false => theme::text(),
        };
        fill(buf, Rect::new(l.list.x, y, l.list.w, 1), " ", base);
        let on = |style: Style| style.patch(bg_of(base));
        let inside = |c: usize| match &d.all[c].link {
            Link::Up(all) => Some(all),
            _ => None,
        };
        match d.rows[i] {
            Row::Database(c) => {
                let c = &d.all[c];
                let (mark, style, state) = match &c.link {
                    Link::Off => ("○", theme::dim(), ""),
                    Link::Connecting => ("◌", theme::matched(), "connecting…"),
                    Link::Up(_) => ("●", theme::link_up(), ""),
                    Link::Failed(why) => {
                        let error = theme::severity(clycody_lsp::Severity::Error);
                        ("✖", error, why.as_str())
                    }
                };
                put(buf, x, y, right, mark, on(style));
                let x = put(buf, x + 2, y, right, &c.target.name(), base);
                put(buf, x + 1, y, right, state, on(style));
            }
            Row::Schema(c, n) => {
                let Some(all) = inside(c) else { continue };
                let Some(name) = all.schemas.get(n) else {
                    continue;
                };
                let x = put(buf, x + 2, y, right, name, on(theme::directory()));
                if !all.tables.iter().any(|t| t.schema == *name) {
                    put(buf, x + 1, y, right, "(no tables)", on(theme::dim()));
                }
            }
            Row::Table(c, t) => {
                let Some(t) = inside(c).and_then(|all| all.tables.get(t)) else {
                    continue;
                };
                let style = if t.view { on(theme::dim()) } else { base };
                put(buf, x + 4, y, right, &t.name, style);
            }
        }
    }
    if d.all.is_empty() {
        put(buf, x, l.list.y, right, "A adds a database.", theme::dim());
    }

    let mut hint =
        "Enter connect or open · Q query · R read again · A add · X remove from the list";
    if let Some(s) = &d.sheet {
        let rows = s.rows();
        let (name, from) = match &s.source {
            Source::Table(t, from) => (t.name.as_str(), *from),
            Source::Query(sql) => (sql.as_str(), 0),
        };
        let title = l.title;
        let count = rows
            .filter(|g| !g.rows.is_empty())
            .map_or_else(String::new, |g| {
                let more = if g.more { "+" } else { "" };
                format!(" rows {}-{}{more} ", from + 1, from + g.rows.len())
            });
        let end = title.right().saturating_sub(count.width() as u16);
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        put(buf, title.x + 1, title.y, end, &name, theme::header());
        put(buf, end, title.y, title.right(), &count, theme::dim());
        match &s.grid {
            None => drop(put(
                buf,
                l.head.x + 1,
                l.head.y,
                l.head.right(),
                "Reading…",
                theme::dim(),
            )),
            Some(Err(e)) => {
                let error = theme::severity(clycody_lsp::Severity::Error);
                let (w, mut rest) = (l.head.w.saturating_sub(2).max(1) as usize, e.clone());
                for y in l.head.y..l.body.bottom() {
                    let line: String = rest.chars().take(w).collect();
                    rest = rest.chars().skip(w).collect();
                    put(buf, l.head.x + 1, y, l.head.right(), &line, error);
                }
            }
            Some(Ok(_)) => draw_sheet(buf, s, l.head, l.body, keys && d.area == Area::Rows),
        }
        if d.area == Area::Rows {
            hint = "Enter change value · N set to NULL · X delete row · R read again · Q query · Esc list";
        }
    }
    if let Some(tab) = app.ws.pane(pl.pane).and_then(|p| p.active_tab()) {
        if !l.sql_head.is_empty() {
            fill(buf, l.sql_head, "─", theme::border());
            let title = format!(" SQL on {} ", d.sql_place().unwrap_or_default());
            let head = l.sql_head;
            put(
                buf,
                head.x + 1,
                head.y,
                head.right(),
                &title,
                theme::header(),
            );
            draw_text(buf, app, tab.id, l.sql, pl.focused && d.area == Area::Sql);
        }
    }
    if d.area == Area::Sql {
        hint = "Ctrl+Enter or F5 run the statement at the cursor, or the selection · Esc results";
    }
    put(
        buf,
        l.hint.x + 1,
        l.hint.y,
        l.hint.right(),
        hint,
        theme::dim(),
    );
}

/// Rows of a table or a query.
fn draw_sheet(buf: &mut Buffer, s: &crate::db_ui::Sheet, head: Rect, body: Rect, focused: bool) {
    use clycody_db::Cell;
    let Some(g) = s.rows() else { return };
    let columns: Vec<_> = s.columns_in(body).collect();
    let end = |x: u16, w: u16| (x + w).min(body.right());
    fill(buf, head, " ", theme::tab_inactive());
    for &(c, x, w) in &columns {
        let bold = theme::tab_inactive().add_modifier(Modifier::BOLD);
        let style = if g.key.contains(&c) {
            bold.add_modifier(Modifier::UNDERLINED)
        } else {
            bold
        };
        put(buf, x, head.y, end(x, w), &g.columns[c], style);
    }
    if g.rows.is_empty() {
        put(
            buf,
            body.x + 1,
            body.y,
            body.right(),
            "No rows",
            theme::dim(),
        );
    }
    for (y, i) in (body.y..body.bottom()).zip(s.pos.scroll..g.rows.len()) {
        let current = i == s.pos.selected;
        let base = match current {
            true => theme::list_selected(false),
            false => theme::text(),
        };
        fill(buf, Rect::new(body.x, y, body.w, 1), " ", base);
        for &(c, x, w) in &columns {
            let Some(cell) = g.rows[i].get(c) else {
                continue;
            };
            let base = match current && c == s.column {
                true => theme::list_selected(focused),
                false => base,
            };
            if current && c == s.column {
                fill(buf, Rect::new(x, y, end(x, w) - x, 1), " ", base);
            }
            let style = match cell {
                Cell::Text(_) => base,
                _ => theme::dim().patch(bg_of(base)),
            };
            put(buf, x, y, end(x, w), &crate::db_ui::one_line(cell), style);
        }
    }
}

fn draw_search(buf: &mut Buffer, app: &App, pl: &PaneLayout) {
    let (s, l) = (&app.search, search_ui::layout(pl.body));
    let fields = [
        ("Search", &s.query, l.query, ""),
        ("Files", &s.files, l.files, "*.php, !vendor"),
    ];
    for (label, input, rect, example) in fields {
        put(buf, pl.body.x + 1, rect.y, rect.x, label, theme::text());
        fill(buf, rect, " ", theme::search_box());
        let (text, style) = match input.window(rect.w as usize).0 {
            "" => (example, theme::dim().patch(bg_of(theme::search_box()))),
            text => (text, theme::search_box()),
        };
        put(buf, rect.x, rect.y, rect.right(), text, style);
    }
    for (rect, label, on) in search_ui::toggles(l, app.find.options) {
        let style = if on {
            theme::list_selected(true)
        } else {
            theme::dim()
        };
        put(buf, rect.x, rect.y, rect.right(), label, style);
    }
    let (summary, failed) = s.summary();
    let style = if failed {
        theme::severity(clycody_lsp::Severity::Error)
    } else {
        theme::dim()
    };
    let sum = l.summary;
    put(buf, sum.x + 1, sum.y, sum.right(), &summary, style);

    let focused = app.search_has_keys() && app.palette.is_none() && s.area == Area::Results;
    for (y, i) in (l.list.y..l.list.bottom()).zip(s.scroll..s.rows.len()) {
        let line = Rect::new(l.list.x, y, l.list.w, 1);
        let selected = i == s.selected;
        let base = if selected {
            theme::list_selected(focused)
        } else {
            theme::text()
        };
        fill(buf, line, " ", base);
        let dim = theme::dim().patch(bg_of(base));
        match s.rows[i] {
            Row::File(g) => {
                let g = &s.groups[g];
                let path = app.relative(&g.path);
                let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
                let max = line.right();
                let x = put(
                    buf,
                    line.x + 1,
                    y,
                    max,
                    if g.open { "▾ " } else { "▸ " },
                    dim,
                );
                let x = put_icon(buf, (x, y), max, theme::file_icon(name), base, selected);
                let x = put(buf, x, y, max, name, base.add_modifier(Modifier::BOLD));
                let x = put(
                    buf,
                    x + 1,
                    y,
                    max,
                    &g.hits.len().to_string(),
                    theme::matched().patch(bg_of(base)),
                );
                put(buf, x + 1, y, max, dir, dim);
            }
            Row::Hit(g, h) => {
                let hit = &s.groups[g].hits[h];
                let number = format!("{:>7}  ", hit.line + 1);
                let x = put(buf, line.x, y, line.right(), &number, dim);
                draw_match(buf, Rect::new(x, y, line.right() - x, 1), base, hit);
            }
        }
    }
}

fn draw_place(buf: &mut Buffer, app: &App, line: Rect, base: Style, p: &Place) {
    let dim = theme::dim().patch(bg_of(base));
    let loc = format!("{}:{}:{}  ", app.relative(&p.path), p.line + 1, p.col + 1);
    let x = put(buf, line.x + 1, line.y, line.right(), &loc, dim);
    draw_match(buf, Rect::new(x, line.y, line.right() - x, 1), base, p);
}

/// Text of a line with what matched marked.
fn draw_match(buf: &mut Buffer, line: Rect, base: Style, p: &Place) {
    let bytes = |chars: usize| {
        p.text
            .char_indices()
            .nth(chars)
            .map_or(p.text.len(), |(i, _)| i)
    };
    let (from, to) = (bytes(p.mark.start), bytes(p.mark.end));
    let marked = theme::matched().patch(bg_of(base));
    let x = put(buf, line.x, line.y, line.right(), &p.text[..from], base);
    let x = put(buf, x, line.y, line.right(), &p.text[from..to], marked);
    put(buf, x, line.y, line.right(), &p.text[to..], base);
}

fn draw_hover(buf: &mut Buffer, h: &Hover) {
    let rect = h.rect;
    if rect.w < 3 || rect.h < 3 {
        return;
    }
    fill(buf, rect, " ", theme::overlay());
    Block::bordered()
        .style(theme::overlay())
        .border_style(theme::border_active())
        .render(r(rect), buf);
    let max_x = rect.right() - 1;
    for (y, line) in (rect.y + 1..rect.bottom() - 1).zip(&h.lines[h.scroll..]) {
        put(buf, rect.x + 2, y, max_x, line, theme::overlay());
    }
    // More text above or below.
    let end = h.scroll + rect.h as usize - 2;
    for (more, y, sym) in [
        (h.scroll > 0, rect.y, "▲"),
        (end < h.lines.len(), rect.bottom() - 1, "▼"),
    ] {
        if more {
            put(buf, max_x - 1, y, max_x, sym, theme::border_active());
        }
    }
}

fn draw_completion(buf: &mut Buffer, c: &crate::completion::Completion) {
    let rect = c.rect;
    if rect.w < 3 || rect.h < 3 || c.shown.is_empty() {
        return;
    }
    fill(buf, rect, " ", theme::overlay());
    Block::bordered()
        .style(theme::overlay())
        .border_style(theme::border_active())
        .render(r(rect), buf);
    let max_x = rect.right() - 1;
    let rows = rect.h as usize - 2;
    for (i, row) in (c.scroll..c.shown.len()).take(rows).enumerate() {
        let y = rect.y + 1 + i as u16;
        let Some(item) = c.item(row) else { break };
        let base = if row == c.selected {
            theme::list_selected(true)
        } else {
            theme::overlay()
        };
        fill(buf, Rect::new(rect.x + 1, y, rect.w - 2, 1), " ", base);
        let tag = clycody_lsp::completion_kind_tag(item.kind);
        put(
            buf,
            rect.x + 1,
            y,
            max_x,
            tag,
            theme::dim().patch(bg_of(base)),
        );
        let detail = item.detail.as_deref().map(|d| truncate(d, 40));
        let detail_w = detail.as_deref().map_or(0, |d| d.width() as u16 + 2);
        let label_max = max_x.saturating_sub(detail_w).max(rect.x + 1);
        let mut x = rect.x + 1 + crate::completion::TAG_WIDTH as u16;
        let positions = &c.shown[row].1;
        for (j, ch) in item.label.chars().enumerate() {
            let style = if positions.contains(&j) {
                theme::matched().bg(base.bg.unwrap_or_default())
            } else {
                base
            };
            x = put(buf, x, y, label_max, &ch.to_string(), style);
        }
        if let Some(d) = detail {
            let dx = max_x.saturating_sub(d.width() as u16 + 1).max(x + 1);
            put(buf, dx, y, max_x, &d, theme::dim().patch(bg_of(base)));
        }
    }
    let end = c.scroll + rows;
    for (more, y, sym) in [
        (c.scroll > 0, rect.y, "▲"),
        (end < c.shown.len(), rect.bottom() - 1, "▼"),
    ] {
        if more {
            put(buf, max_x - 1, y, max_x, sym, theme::border_active());
        }
    }
}

fn bg_of(style: Style) -> Style {
    match style.bg {
        Some(bg) => Style::default().bg(bg),
        None => Style::default(),
    }
}

fn draw_status(buf: &mut Buffer, app: &App) {
    let area = app.frame.status;
    if area.is_empty() {
        return;
    }
    fill(buf, area, " ", theme::status());
    if let Some((label, hint)) = app.magic_hint(area.w as usize) {
        let x = area.x + label.width() as u16;
        put(
            buf,
            area.x,
            area.y,
            area.right(),
            label,
            theme::status_item_active(),
        );
        put(buf, x + 1, area.y, area.right(), &hint, theme::status());
        return;
    }
    let editor = app.active_editor();
    let mut right = String::new();
    if let Some((_, tab, doc)) = editor {
        if let (Some(b), Some(v)) = (app.docs.get(&doc), app.views.get(&tab)) {
            let (l, c) = b.char_to_line_col(v.sel.head);
            if !v.sel.is_empty() {
                right.push_str(&format!("({} selected)  ", v.sel.range().len()));
            }
            let eol = match b.line_ending() {
                clycody_core::LineEnding::Lf => "LF",
                clycody_core::LineEnding::Crlf => "CRLF",
            };
            let lang = app.lang(doc).map_or("Plain Text", |l| l.name());
            right.push_str(&format!(
                "Ln {}, Col {}  {eol}  UTF-8  {lang}  ",
                l + 1,
                c + 1
            ));
        }
    }
    if let Some(s) = app.lsp_status() {
        right.push_str(&format!("{}  ", truncate(&s, 30)));
    }
    if app.ws.zoomed().is_some() {
        right.push_str("FULL  ");
    }
    right.push_str("cua ");
    let rw = right.width() as u16;
    let right_x = area.right().saturating_sub(rw);
    put(buf, right_x, area.y, area.right(), &right, theme::status());
    let mut left_x = area.x;
    for (item, rect, label) in app.status_item_rects() {
        if rect.right() >= right_x {
            break;
        }
        let style = if app.status_item_active(item) {
            theme::status_item_active()
        } else {
            theme::status()
        };
        put(buf, rect.x, rect.y, rect.right(), &label, style);
        left_x = rect.right() + 1;
    }
    let area = Rect::new(left_x, area.y, area.right().saturating_sub(left_x), 1);
    let left_max = right_x.saturating_sub(1);
    match &app.status {
        Some(s) => {
            let style = if s.warn {
                theme::status_warn()
            } else {
                theme::status()
            };
            let text = format!(" {} ", s.text);
            // A message is temporary and says more than what it covers: a
            // long one takes the space of the cursor position, then of the
            // buttons.
            let bar = app.frame.status;
            let w = text.width() as u16;
            let (x, max) = if w <= left_max.saturating_sub(area.x) {
                (area.x, left_max)
            } else if w <= area.w {
                (area.x, bar.right())
            } else {
                (bar.x, bar.right())
            };
            if max > left_max {
                // No half-covered leftovers.
                fill(buf, Rect::new(x, area.y, max - x, 1), " ", theme::status());
            }
            put(buf, x, area.y, max, &text, style);
        }
        None if app.diag_at_cursor().is_some() => {
            let d = app.diag_at_cursor().expect("checked");
            let msg = format!(
                " {} {}",
                severity_icon(d.severity),
                d.message.lines().next().unwrap_or_default()
            );
            put(buf, area.x, area.y, left_max, &msg, theme::status());
        }
        None => {
            let mut left = String::from(" clycody");
            if let Some((_, _, doc)) = editor {
                left.push_str("  ");
                left.push_str(&app.display_path(doc));
                if app.docs.get(&doc).is_some_and(DocumentBuffer::is_dirty) {
                    left.push_str(" ●");
                }
            }
            put(buf, area.x, area.y, left_max, &left, theme::status());
        }
    }
}

fn draw_prompt(buf: &mut Buffer, p: &Prompt) {
    let rect = p.rect;
    if rect.w < 8 || rect.h < 3 {
        return;
    }
    fill(buf, rect, " ", theme::overlay());
    Block::bordered()
        .title(truncate(&p.title, rect.w as usize - 2))
        .style(theme::overlay())
        .border_style(theme::border_active())
        .render(r(rect), buf);
    let (x, max_x) = (rect.x + 2, rect.right() - 2);
    if let Some(input) = &p.input {
        let (text, _) = input.window((max_x - x) as usize);
        let hidden = p.secret().then(|| "•".repeat(text.width()));
        let text = hidden.as_deref().unwrap_or(text);
        put(buf, x, rect.y + 1, max_x, text, theme::overlay());
    }
    let fg = if p.failed {
        theme::severity(clycody_lsp::Severity::Error)
    } else {
        theme::dim()
    };
    let style = fg.bg(theme::overlay_bg());
    put(buf, x, rect.bottom() - 2, max_x, &p.note, style);
}

/// The column of icons of the command center.
fn draw_quick(buf: &mut Buffer, p: &PaletteState) {
    let line = Rect::new(p.bar.x, p.bar.y, p.bar.w.min(1), p.bar.h);
    fill(buf, line, "│", theme::border().bg(theme::overlay_bg()));
    for (i, rect) in quick::buttons(p.bar) {
        let chosen = p.quick == Some(i);
        let base = if chosen {
            theme::list_selected(true)
        } else {
            theme::overlay()
        };
        fill(buf, Rect::new(rect.x, rect.y, rect.w, 1), " ", base);
        let (glyph, fg) = theme::action_icon(QUICK[i].icon);
        let style = match fg {
            Some(fg) if !chosen => base.fg(fg),
            _ => base,
        };
        let x = rect.x + rect.w.saturating_sub(glyph.width() as u16) / 2;
        put(buf, x, rect.y, rect.right(), &glyph, style);
    }
}

fn draw_palette(buf: &mut Buffer, p: &PaletteState) {
    let rect = p.rect;
    if rect.w < 4 || rect.h < 3 {
        return;
    }
    let title = match p.palette.mode() {
        Mode::Files => " Go to File ",
        Mode::Commands => " Commands ",
        Mode::GotoLine => " Go to Line ",
        Mode::Everything => " Command Center ",
    };
    fill(buf, rect, " ", theme::overlay());
    Block::bordered()
        .title(title)
        .style(theme::overlay())
        .border_style(theme::border_active())
        .render(r(rect), buf);
    let inner_x = rect.x + 1;
    let max_x = rect.right() - 1;
    put(
        buf,
        inner_x + 1,
        rect.y + 1,
        max_x,
        &p.palette.query,
        theme::overlay(),
    );
    if p.palette.mode() == Mode::Everything {
        let dim = theme::dim().bg(theme::overlay_bg());
        if p.palette.query.is_empty() {
            let text = "Search commands, tabs, settings, themes and files";
            put(buf, inner_x + 1, rect.y + 1, max_x, text, dim);
        }
        let keys = match p.quick.and_then(|i| QUICK.get(i)) {
            Some(q) => format!(" {} │ ↑↓ choose  ←→ list  Enter run ", q.label),
            None => " ↑↓ choose  Tab section  ←→ actions  Enter run  Esc close ".into(),
        };
        let x = max_x.saturating_sub(keys.width() as u16 + 1).max(inner_x);
        put(buf, x, rect.bottom() - 1, max_x, &keys, dim);
        draw_quick(buf, p);
    }
    let max_x = max_x.saturating_sub(p.bar.w);
    for row in 0..p.visible {
        let idx = p.palette.scroll + row;
        let Some(item) = p.items.get(idx) else { break };
        let y = rect.y + 2 + row as u16;
        if y >= rect.bottom() - 1 {
            break;
        }
        if item.action == PaletteAction::Heading {
            let accent = theme::border_active().bg(theme::overlay_bg());
            let rule = Rect::new(inner_x + 1, y, (max_x - inner_x).saturating_sub(2), 1);
            fill(buf, rule, "─", theme::border().bg(theme::overlay_bg()));
            let title = format!("{} ", item.label);
            put(
                buf,
                inner_x + 1,
                y,
                max_x,
                &title,
                accent.add_modifier(Modifier::BOLD),
            );
            continue;
        }
        let selected = idx == p.palette.selected;
        let base = if selected {
            theme::list_selected(p.quick.is_none())
        } else {
            theme::overlay()
        };
        fill(buf, Rect::new(inner_x, y, max_x - inner_x, 1), " ", base);
        let detail_w = item.detail.width() as u16;
        let label_max = max_x.saturating_sub(detail_w + 2);
        let icon = match &item.action {
            PaletteAction::OpenFile(path) => {
                theme::file_icon(path.rsplit('/').next().unwrap_or(path))
            }
            _ => None,
        };
        let indent = if p.palette.mode() == Mode::Everything {
            2
        } else {
            0
        };
        let mut x = put_icon(
            buf,
            (inner_x + 1 + indent, y),
            label_max,
            icon,
            base,
            selected,
        );
        for (i, ch) in item.label.chars().enumerate() {
            let style = if item.positions.contains(&i) {
                theme::matched().bg(base.bg.unwrap_or_default())
            } else {
                base
            };
            x = put(buf, x, y, label_max, &ch.to_string(), style);
        }
        if detail_w > 0 {
            put(
                buf,
                max_x.saturating_sub(detail_w + 1),
                y,
                max_x,
                &item.detail,
                theme::dim().bg(base.bg.unwrap_or_default()),
            );
        }
    }
}

/// Terminal cursor cell: palette input, or the focused editor's caret.
pub fn cursor_position(app: &App) -> Option<(u16, u16)> {
    if let Some(st) = &app.settings_ui {
        if st.edit.is_some() || st.capture {
            return None;
        }
        let l = crate::settings_ui::layout(app.frame.area);
        let x = l.search.x + 1 + st.query.width() as u16;
        return (x < l.search.right()).then_some((x, l.search.y));
    }
    if let Some(p) = &app.prompt {
        let (_, col) = p
            .input
            .as_ref()?
            .window(p.rect.w.saturating_sub(4) as usize);
        return Some((p.rect.x + 2 + col as u16, p.rect.y + 1));
    }
    if let Some(p) = &app.palette {
        let x = p.rect.x + 2 + p.palette.query.width() as u16;
        return (x < p.rect.right().saturating_sub(1)).then_some((x, p.rect.y + 1));
    }
    if app.terminal_has_keys() {
        let s = app.shown_session()?;
        let (r, c) = s.emu.cursor()?;
        let a = app.frame.pane(app.ws.focused())?.body;
        return (s.exited.is_none() && r < a.h && c < a.w).then_some((a.x + c, a.y + r));
    }
    if app.focus != Focus::Editor {
        return None;
    }
    if app.find_has_keys() {
        let f = &app.find;
        let field = f.field_rect();
        let (input, y) = match f.field {
            Field::Query => (&f.query, field.y),
            Field::Replace => (&f.replacement, field.y + 1),
        };
        let (_, col) = input.window(field.w as usize);
        return (!field.is_empty()).then_some((field.x + col as u16, y));
    }
    if app.search_has_keys() {
        let (s, l) = (
            &app.search,
            search_ui::layout(app.body_of(app.ws.focused())),
        );
        let (input, field) = match s.area {
            Area::Query => (&s.query, l.query),
            Area::Files => (&s.files, l.files),
            Area::Results => return None,
        };
        let (_, col) = input.window(field.w as usize);
        return (!field.is_empty()).then_some((field.x + col as u16, field.y));
    }
    let (pane, tab, doc) = app.active_editor()?;
    let body = app.text_rect(pane);
    let (buf, view) = (app.docs.get(&doc)?, app.views.get(&tab)?);
    let (line, col) = buf.char_to_line_col(view.sel.head);
    let dcol = editor::display_col(&buf.line_text(line), col, app.cfg.tab_width);
    if line < view.scroll_line || dcol < view.scroll_col {
        return None;
    }
    let x =
        body.x as usize + editor::gutter_width(buf.len_lines()) as usize + dcol - view.scroll_col;
    let rows = visible_lines(app, tab, view.scroll_line, body.h as usize, buf.len_lines());
    let y = body.y as usize + rows.iter().position(|l| *l == line)?;
    (x < body.right() as usize && y < body.bottom() as usize).then_some((x as u16, y as u16))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}
