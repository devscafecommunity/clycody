//! The command center: one window in the middle of the screen with open
//! tabs, every command, settings, themes and files. It is the palette with
//! all of them as candidates, in titled sections.

use std::cmp::Reverse;

use clycody_config::{SettingInfo, SettingKind, SettingValue, settings};
use clycody_layout::palette::{Mode, Ranked, rank};
use clycody_layout::{Action, Rect};

use crate::app::{App, Focus, PaletteAction, PaletteItem};

/// Results shown per section while searching.
const MATCHES: usize = 6;
/// Widest value shown beside a setting.
const VALUE_WIDTH: usize = 24;

/// Sections of commands, by the first part of the action ids.
pub(crate) const COMMAND_SECTIONS: &[(&str, &[&str])] = &[
    (
        "Tabs and layout",
        &[
            "tab", "magic", "split", "focus", "layout", "dock", "view", "panel",
        ],
    ),
    ("Files", &["file", "app"]),
    (
        "Go to and search",
        &["palette", "find", "search", "nav", "lsp", "problem"],
    ),
    ("Edit", &["edit", "fold"]),
    (
        "Terminal and tools",
        &[
            "terminal",
            "agents",
            "tunnels",
            "databases",
            "docker",
            "git",
        ],
    ),
    (
        "Preferences and preview",
        &["settings", "theme", "markdown"],
    ),
];

struct Section {
    title: &'static str,
    items: Vec<PaletteItem>,
    /// Listed before anything is typed.
    browse: bool,
}

fn item(label: String, detail: String, action: PaletteAction) -> PaletteItem {
    PaletteItem {
        label,
        detail,
        positions: Vec::new(),
        action,
    }
}

/// A search result: its score, and the row with the matched letters marked.
fn matched((score, positions, item): (i32, Vec<usize>, PaletteItem)) -> (i32, PaletteItem) {
    (score, PaletteItem { positions, ..item })
}

/// Settings Enter changes on the spot; the others open the settings window.
fn steps(s: &SettingInfo) -> bool {
    matches!(s.kind, SettingKind::Bool | SettingKind::Choice(_))
}

impl App {
    /// A row running `a`, with its shortcuts.
    pub(crate) fn command_item(&self, a: Action) -> PaletteItem {
        let chords = self.keymap.chords_for(a);
        let chords: Vec<String> = chords.iter().map(ToString::to_string).collect();
        item(a.title().into(), chords.join("  "), PaletteAction::Run(a))
    }

    fn center_tabs(&self) -> Vec<PaletteItem> {
        let active = self.ws.active_tab().map(|t| t.id);
        let panes = self.ws.panes();
        let tabs = panes.flat_map(|p| p.tabs.iter().map(move |t| (p.id, t)));
        tabs.map(|(pane, t)| {
            let info = self.tab_info(t.content);
            let dirty = if info.dirty { " ●" } else { "" };
            let place = match t.content.doc() {
                _ if active == Some(t.id) => "current".into(),
                Some(doc) => self.display_path(doc),
                None => String::new(),
            };
            let go = PaletteAction::GoToTab(pane, t.id);
            item(format!("{}{dirty}", info.title), place, go)
        })
        .collect()
    }

    fn center_settings(&self, languages: bool) -> Vec<PaletteItem> {
        let wanted = |s: &SettingInfo| (s.category == "Languages") == languages;
        let row = |s: SettingInfo| {
            let value = self.settings().get(&s.key).map(|v| v.display());
            let value = crate::sessions::shorten(&value.unwrap_or_default(), VALUE_WIDTH);
            let label = format!("{}: {}", s.category, s.title);
            item(label, value, PaletteAction::Setting(s.key))
        };
        settings().into_iter().filter(wanted).map(row).collect()
    }

    fn center_themes(&self) -> Vec<PaletteItem> {
        let current = &self.settings().appearance.theme;
        let row = |t: clycody_theme::ThemeInfo| {
            let detail = if t.id == *current { "current" } else { "" };
            let label = format!("Theme: {}", t.name);
            item(label, detail.into(), PaletteAction::Theme(t.id))
        };
        self.theme_list().into_iter().map(row).collect()
    }

    fn center_sections(&self) -> Vec<Section> {
        let section = |title, items| Section {
            title,
            items,
            browse: true,
        };
        let mut out = vec![section("Open tabs", self.center_tabs())];
        for (title, groups) in COMMAND_SECTIONS {
            let inside = |a: &&Action| groups.contains(&a.id().split('.').next().unwrap_or(""));
            let actions = Action::ALL.iter().filter(inside);
            out.push(section(
                title,
                actions.map(|a| self.command_item(*a)).collect(),
            ));
        }
        out.push(section("Settings", self.center_settings(false)));
        out.push(section("Themes", self.center_themes()));
        // Too many to browse: they appear once something is typed.
        out.push(Section {
            browse: false,
            ..section("Language settings", self.center_settings(true))
        });
        out
    }

    /// Rows for `needle`: everything in order, or the best matches, the
    /// section with the best one first.
    pub(crate) fn center_items(&self, needle: &str) -> Vec<PaletteItem> {
        let sections = self.center_sections();
        let mut found: Vec<(i32, &str, Vec<PaletteItem>)> = Vec::new();
        if needle.is_empty() {
            let shown = sections.into_iter().filter(|s| s.browse);
            found.extend(shown.map(|s| (0, s.title, s.items)));
        } else {
            let mut all: Vec<(&str, Vec<(i32, PaletteItem)>)> = Vec::new();
            for s in &sections {
                let labels: Vec<&str> = s.items.iter().map(|i| i.label.as_str()).collect();
                let hit = |r: Ranked| (r.score, r.positions, s.items[r.index].clone());
                let hits = rank(needle, &labels, MATCHES).into_iter().map(hit);
                all.push((s.title, hits.map(matched).collect()));
            }
            // A workspace has thousands: only the matches become rows.
            let hits = self.rank_files(needle, MATCHES).into_iter();
            let hits = hits.map(|(score, positions, path)| {
                let open = PaletteAction::OpenFile(path.clone());
                (score, positions, item(path, String::new(), open))
            });
            all.push(("Workspace files", hits.map(matched).collect()));
            let best = all
                .iter()
                .flat_map(|(_, hits)| hits)
                .map(|(score, _)| *score);
            // Scattered letters match nearly anything: keep what comes close.
            let enough = best.max().unwrap_or(0) / 2;
            for (title, hits) in all {
                let score = hits.first().map_or(0, |(score, _)| *score);
                let close = hits.into_iter().filter(|(score, _)| *score >= enough);
                found.push((score, title, close.map(|(_, item)| item).collect()));
            }
            found.sort_by_key(|(score, ..)| Reverse(*score));
        }
        let mut out = Vec::new();
        for (_, title, items) in found.into_iter().filter(|(_, _, items)| !items.is_empty()) {
            out.push(item(title.into(), String::new(), PaletteAction::Heading));
            out.extend(items);
        }
        if out.is_empty() {
            out.push(item(
                "Nothing found".into(),
                String::new(),
                PaletteAction::None,
            ));
        }
        out
    }

    /// Moves the highlight by `delta` rows, never onto a section title.
    pub(crate) fn palette_move(&mut self, delta: isize) {
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        let (len, visible) = (p.items.len(), p.visible);
        p.palette.move_selection(delta, len, visible);
        let heading = |i: usize| {
            let action = p.items.get(i).map(|i| &i.action);
            action == Some(&PaletteAction::Heading)
        };
        let mut at = p.palette.selected;
        // A title always has rows after it, so down always ends.
        let up = delta < 0 && (0..at).any(|i| !heading(i));
        while heading(at) {
            at = if up { at - 1 } else { at + 1 };
        }
        p.palette.selected = at;
        p.palette.ensure_visible(visible);
        if at > 0 && heading(at - 1) && p.palette.scroll == at && visible > 1 {
            p.palette.scroll = at - 1;
        }
    }

    /// Tab key in the command center: first row of the next section.
    pub(crate) fn palette_section(&mut self, forward: bool) {
        let Some(p) = self.palette.as_ref() else {
            return;
        };
        let at = p.palette.selected;
        let rows = p.items.iter().enumerate();
        let titles = rows.filter(|(_, i)| i.action == PaletteAction::Heading);
        let titles: Vec<usize> = titles.map(|(i, _)| i).collect();
        let Some(current) = titles.iter().rposition(|t| *t < at) else {
            return;
        };
        let n = titles.len();
        let next = titles[(current + if forward { 1 } else { n - 1 }) % n];
        let visible = p.visible;
        if let Some(p) = self.palette.as_mut() {
            p.palette.selected = next + 1;
            // The title goes to the top, as far as the list allows.
            p.palette.scroll = next.min(p.items.len().saturating_sub(visible));
        }
    }

    /// Enter on a tab, setting or theme.
    pub(crate) fn run_center(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::GoToTab(pane, tab) => {
                self.close_palette();
                self.ws.activate(pane, tab);
                self.focus = Focus::Editor;
            }
            // These keep the window open, to see the effect and try others.
            PaletteAction::Theme(id) => {
                if let Some(s) = clycody_config::setting("appearance.theme") {
                    self.write_setting(&s, Some(SettingValue::Text(id)));
                }
            }
            PaletteAction::Setting(key) => match clycody_config::setting(&key) {
                Some(s) if steps(&s) => self.step_setting(&s, 1),
                Some(s) => {
                    self.close_palette();
                    self.open_settings_query(&s.title);
                }
                None => {}
            },
            _ => {}
        }
    }

    /// Box of the command center. Its size does not follow the results.
    pub(crate) fn center_rect(area: Rect) -> Rect {
        area.centered(
            area.w.saturating_sub(4).min(100),
            area.h.saturating_sub(4).clamp(4, 30),
        )
    }

    /// Whether the palette is the command center.
    pub(crate) fn in_center(&self) -> bool {
        let mode = self.palette.as_ref().map(|p| p.palette.mode());
        mode == Some(Mode::Everything)
    }
}
