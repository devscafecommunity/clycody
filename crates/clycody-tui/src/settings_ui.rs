//! The settings window: every setting and shortcut in one searchable list,
//! changed in place with the keyboard or the mouse and saved at once.
//!
//! Kept deliberately flat: one search box, a few sections, one list. Each
//! row says what it is, its value, and where that value comes from; the
//! keys that change it are always shown at the bottom.

use clycody_config::{ConfigSources, Layer, SettingInfo, SettingKind, SettingValue, settings};
use clycody_layout::{Action, Chord, Key, Keymap, Rect, Scope};

use crate::app::App;
use crate::input::KeyInput;

/// Sections, in order. "All" and "Modified" are views over the others.
pub const SECTIONS: &[&str] = &[
    "All",
    "Modified",
    "Appearance",
    "Editor",
    "Files",
    "Formatting",
    "Layout",
    "Linting",
    "Languages",
    "Shortcuts",
];

const SHORTCUTS: &str = "Shortcuts";

/// What a list row is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Section title (not selectable).
    Header(&'static str),
    /// A setting.
    Setting(SettingInfo),
    /// The shortcuts of an action.
    Shortcut(Action),
}

/// One row, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    /// Section title row.
    pub header: bool,
    /// Left text.
    pub title: String,
    /// Right text (value or shortcuts).
    pub value: String,
    /// Changed from the default in the file being edited.
    pub modified: bool,
    /// Can't be changed here (e.g. a command in the workspace file).
    pub locked: bool,
}

/// Areas of the window for a given screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsLayout {
    /// Whole window, border included.
    pub outer: Rect,
    /// "User" and "Workspace" tabs.
    pub tabs: [Rect; 2],
    /// Search box.
    pub search: Rect,
    /// Section list.
    pub sections: Rect,
    /// Rows.
    pub list: Rect,
    /// Column where values start.
    pub value_x: u16,
    /// Description of the selected row.
    pub detail: Rect,
    /// Key hints.
    pub hints: Rect,
}

/// Lays the window out in `area`.
pub fn layout(area: Rect) -> SettingsLayout {
    let w = area.w.saturating_sub(4).min(120);
    let h = area.h.saturating_sub(2);
    let outer = Rect::new(area.x + (area.w - w) / 2, area.y + 1, w, h);
    let x = outer.x + 1;
    let iw = outer.w.saturating_sub(2);
    let top = outer.y + 1;
    let user = Rect::new(x + iw.saturating_sub(23), top, 8, 1);
    let ws = Rect::new(user.right() + 1, top, 13, 1);
    let search = Rect::new(x + 1, top + 2, iw.saturating_sub(2), 1);
    let body_y = top + 4;
    let detail_h = 3;
    let body_h = outer.bottom().saturating_sub(body_y + detail_h + 3);
    let sections_w = 14.min(iw / 4);
    let sections = Rect::new(x, body_y, sections_w, body_h);
    let list = Rect::new(
        sections.right() + 1,
        body_y,
        iw.saturating_sub(sections_w + 1),
        body_h,
    );
    let value_x = list.x + (list.w / 2).min(36);
    let detail = Rect::new(x + 1, list.bottom() + 1, iw.saturating_sub(2), detail_h);
    let hints = Rect::new(
        x + 1,
        outer.bottom().saturating_sub(2),
        iw.saturating_sub(2),
        1,
    );
    SettingsLayout {
        outer,
        tabs: [user, ws],
        search,
        sections,
        list,
        value_x,
        detail,
        hints,
    }
}

/// State of the open settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsState {
    /// Search text.
    pub query: String,
    /// Index into [`SECTIONS`].
    pub section: usize,
    /// File being edited.
    pub layer: Layer,
    /// Selected row (an index into the rows; never a header).
    pub selected: usize,
    /// First visible row.
    pub scroll: usize,
    /// Text being typed for the selected setting.
    pub edit: Option<String>,
    /// Waiting for the keys of a new shortcut.
    pub capture: bool,
    /// Last problem (bad value, file error), shown in the detail area.
    pub error: Option<String>,
}

impl SettingsState {
    fn new(section: usize) -> Self {
        Self {
            query: String::new(),
            section,
            layer: Layer::User,
            selected: 0,
            scroll: 0,
            edit: None,
            capture: false,
            error: None,
        }
    }
}

fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::User => "User",
        Layer::Project => "Workspace",
    }
}

fn matches(query: &str, fields: &[&str]) -> bool {
    let q = query.to_lowercase();
    q.split_whitespace()
        .all(|word| fields.iter().any(|f| f.to_lowercase().contains(word)))
}

fn chords_text(chords: &[Chord]) -> String {
    if chords.is_empty() {
        return "—".into();
    }
    chords
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("  ")
}

impl App {
    /// Opens the settings window with `query` typed in.
    pub(crate) fn open_settings_query(&mut self, query: &str) {
        self.open_settings(false);
        if let Some(st) = self.settings_ui.as_mut() {
            st.query = query.into();
        }
        self.settings_select(0, 1);
    }

    /// Opens the settings window (`shortcuts`: on the shortcuts section).
    pub(crate) fn open_settings(&mut self, shortcuts: bool) {
        let section = if shortcuts {
            SECTIONS.iter().position(|s| *s == SHORTCUTS).unwrap_or(0)
        } else {
            0
        };
        self.palette = None;
        self.completion = None;
        self.settings_ui = Some(SettingsState::new(section));
        self.settings_select(0, 1);
    }

    fn sources(&self) -> Result<&ConfigSources, String> {
        self.config_sources
            .as_ref()
            .ok_or_else(|| "settings cannot be saved in this session".to_string())
    }

    /// Where the effective value of `key` comes from.
    pub fn setting_origin(&self, key: &str) -> &'static str {
        let Some(src) = self.config_sources.as_ref() else {
            return "Default";
        };
        if src.flag_value(key).is_some() {
            "--set flag (this session only)"
        } else if src.layer_value(Layer::Project, key).is_some() {
            "Workspace settings"
        } else if src.layer_value(Layer::User, key).is_some() {
            "User settings"
        } else {
            "Default"
        }
    }

    fn set_in_layer(&self, layer: Layer, key: &str) -> bool {
        self.config_sources
            .as_ref()
            .is_some_and(|s| s.layer_value(layer, key).is_some())
    }

    /// Actions with a user-defined shortcut.
    fn customized_actions(&self) -> Vec<Action> {
        let Some(src) = self.config_sources.as_ref() else {
            return Vec::new();
        };
        let default = Keymap::cua();
        let mut out = Vec::new();
        for o in src.user_overrides() {
            match o.action {
                Some(a) => out.push(a),
                // An unbinding customizes the actions that had those keys.
                None => out.extend(
                    default
                        .bindings()
                        .iter()
                        .filter(|b| b.scope == o.scope && b.chord == o.chord)
                        .map(|b| b.action),
                ),
            }
        }
        out
    }

    /// Rows for the current section and search.
    pub fn settings_rows(&self) -> Vec<Row> {
        let Some(st) = self.settings_ui.as_ref() else {
            return Vec::new();
        };
        let section = SECTIONS[st.section];
        let modified_only = section == "Modified";
        let all = matches!(section, "All" | "Modified") || !st.query.is_empty();
        let custom = self.customized_actions();
        let mut rows = Vec::new();
        let mut last: Option<&'static str> = None;
        for s in settings() {
            if !all && s.category != section && !(section == SHORTCUTS && s.category == "Keyboard")
            {
                continue;
            }
            if modified_only && !self.set_in_layer(st.layer, &s.key) {
                continue;
            }
            if !matches(&st.query, &[&s.title, &s.key, &s.description, s.category]) {
                continue;
            }
            let cat = if s.category == "Keyboard" {
                SHORTCUTS
            } else {
                s.category
            };
            if all && last != Some(cat) {
                rows.push(Row::Header(cat));
                last = Some(cat);
            }
            rows.push(Row::Setting(s));
        }
        if all || section == SHORTCUTS {
            let mut header = last == Some(SHORTCUTS) || !all;
            for &a in Action::ALL {
                if modified_only && !custom.contains(&a) {
                    continue;
                }
                let chords = chords_text(&self.keymap.chords_for(a));
                if !matches(&st.query, &[a.title(), a.id(), &chords, SHORTCUTS]) {
                    continue;
                }
                if !header {
                    rows.push(Row::Header(SHORTCUTS));
                    header = true;
                }
                rows.push(Row::Shortcut(a));
            }
        }
        rows
    }

    /// The rows, ready to draw.
    pub fn settings_row_views(&self, rows: &[Row]) -> Vec<RowView> {
        let Some(st) = self.settings_ui.as_ref() else {
            return Vec::new();
        };
        let custom = self.customized_actions();
        rows.iter()
            .map(|row| match row {
                Row::Header(h) => RowView {
                    header: true,
                    title: (*h).into(),
                    value: String::new(),
                    modified: false,
                    locked: false,
                },
                Row::Setting(s) => RowView {
                    header: false,
                    title: s.title.clone(),
                    value: self
                        .settings()
                        .get(&s.key)
                        .map(|v| match (&s.kind, v) {
                            (SettingKind::Bool, SettingValue::Bool(b)) => {
                                if b { "[x] on" } else { "[ ] off" }.into()
                            }
                            (SettingKind::Choice(_), v) => format!("‹ {} ›", v.display()),
                            (SettingKind::Theme, v) => {
                                format!("‹ {} ›", self.theme_name(&v.display()))
                            }
                            (SettingKind::List, v) if v.display().is_empty() => "(none)".into(),
                            (_, v) => v.display(),
                        })
                        .unwrap_or_default(),
                    modified: self.set_in_layer(st.layer, &s.key),
                    locked: st.layer == Layer::Project && !s.project_safe,
                },
                Row::Shortcut(a) => RowView {
                    header: false,
                    title: a.title().into(),
                    value: chords_text(&self.keymap.chords_for(*a)),
                    modified: custom.contains(a),
                    locked: false,
                },
            })
            .collect()
    }

    /// Lines describing the selected row.
    pub fn settings_detail(&self, rows: &[Row]) -> Vec<String> {
        let Some(st) = self.settings_ui.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match rows.get(st.selected) {
            Some(Row::Setting(s)) => {
                out.push(s.description.clone());
                let mut from = format!("{}  ·  from: {}", s.key, self.setting_origin(&s.key));
                if st.layer == Layer::Project && !s.project_safe {
                    from.push_str("  ·  user settings only (it runs a program)");
                }
                out.push(from);
            }
            Some(Row::Shortcut(a)) => {
                out.push(format!("Shortcut for “{}”.", a.title()));
                out.push(format!(
                    "{}  ·  shortcuts are saved in your user settings",
                    a.id()
                ));
            }
            _ if SECTIONS[st.section] == "Modified" && st.query.is_empty() => out.push(format!(
                "Nothing is set in the {} settings yet: every value is the default.",
                layer_name(st.layer)
            )),
            _ => out.push("Nothing matches the search.".into()),
        }
        if let Some(e) = &st.error {
            out.push(format!("⚠ {e}"));
        } else if st.capture {
            out.push(
                "Press the new shortcut… (Backspace removes the shortcut, Esc cancels)".into(),
            );
        } else if let Some(text) = &st.edit {
            out.push(format!("New value: {text}▏  (Enter saves, Esc cancels)"));
        }
        out
    }

    /// Key hints for the bottom line.
    pub fn settings_hints(&self) -> &'static str {
        match self.settings_ui.as_ref() {
            Some(st) if st.capture => "press keys · Backspace remove · Esc cancel",
            Some(st) if st.edit.is_some() => "type · Enter save · Esc cancel",
            _ => {
                "↑↓ choose · Enter change · ←→ adjust · Del reset · Tab section · F2 User/Workspace · Esc close"
            }
        }
    }

    // ----- changing values ------------------------------------------------

    fn after_save(&mut self, message: String) {
        let Ok(src) = self.sources() else { return };
        let loaded = src.load();
        self.reload_config(loaded);
        if let Some(st) = self.settings_ui.as_mut() {
            st.error = None;
        }
        // Keep a restart notice; otherwise say what changed.
        if !self
            .status
            .as_ref()
            .is_some_and(|s| s.text.contains("restart"))
        {
            self.info(message);
        }
    }

    fn fail(&mut self, e: String) {
        match self.settings_ui.as_mut() {
            Some(st) => st.error = Some(e),
            None => self.warn(e),
        }
    }

    pub(crate) fn write_setting(&mut self, s: &SettingInfo, value: Option<SettingValue>) {
        let window = self.settings_ui.as_ref();
        let layer = window.map_or(Layer::User, |st| st.layer);
        let result = self
            .sources()
            .and_then(|src| src.set(layer, &s.key, value.as_ref()));
        match (result, value) {
            (Ok(()), Some(v)) => self.after_save(format!(
                "{} = {} ({} settings)",
                s.title,
                v.display(),
                layer_name(layer)
            )),
            (Ok(()), None) => self.after_save(format!(
                "{} reset ({} settings)",
                s.title,
                layer_name(layer)
            )),
            (Err(e), _) => self.fail(e),
        }
    }

    /// Changes the selected setting a step: toggles, cycles or adds `dir`.
    pub(crate) fn step_setting(&mut self, s: &SettingInfo, dir: i64) {
        let Some(current) = self.settings().get(&s.key) else {
            return;
        };
        let new = match (&s.kind, current) {
            (SettingKind::Bool, SettingValue::Bool(b)) => SettingValue::Bool(!b),
            (SettingKind::Choice(options), SettingValue::Text(t)) => {
                let i = options.iter().position(|o| *o == t).unwrap_or(0) as i64;
                let n = options.len() as i64;
                SettingValue::Text(options[((i + dir).rem_euclid(n)) as usize].into())
            }
            (SettingKind::Theme, _) => SettingValue::Text(self.next_theme(dir)),
            (SettingKind::Int { min, max }, SettingValue::Int(v)) => {
                let next = (v + dir).clamp(*min, *max);
                if next == v {
                    return;
                }
                SettingValue::Int(next)
            }
            _ => return,
        };
        self.write_setting(s, Some(new));
    }

    fn activate_row(&mut self, row: &Row) {
        match row {
            Row::Header(_) => {}
            Row::Setting(s)
                if !s.project_safe
                    && self
                        .settings_ui
                        .as_ref()
                        .is_some_and(|st| st.layer == Layer::Project) =>
            {
                self.fail(format!(
                    "{} can only be set in your user settings (F2)",
                    s.title
                ));
            }
            Row::Setting(s) => match s.kind {
                SettingKind::Bool | SettingKind::Choice(_) | SettingKind::Theme => {
                    self.step_setting(s, 1)
                }
                _ => {
                    let text = self
                        .settings()
                        .get(&s.key)
                        .map(|v| v.display())
                        .unwrap_or_default();
                    if let Some(st) = self.settings_ui.as_mut() {
                        st.edit = Some(text);
                        st.error = None;
                    }
                }
            },
            Row::Shortcut(_) => {
                if let Some(st) = self.settings_ui.as_mut() {
                    st.capture = true;
                    st.error = None;
                }
            }
        }
    }

    fn reset_row(&mut self, row: &Row) {
        match row {
            Row::Header(_) => {}
            Row::Setting(s) => self.write_setting(s, None),
            Row::Shortcut(a) => {
                let a = *a;
                let default = Keymap::cua();
                let result = self.sources().and_then(|src| {
                    src.remove_overrides(|o| {
                        o.action == Some(a)
                            || (o.action.is_none()
                                && default.bindings().iter().any(|b| {
                                    b.action == a && b.scope == o.scope && b.chord == o.chord
                                }))
                    })
                });
                match result {
                    Ok(()) => self.after_save(format!("{}: default shortcut", a.title())),
                    Err(e) => self.fail(e),
                }
            }
        }
    }

    /// Binds the keys just pressed to the selected action.
    fn capture_shortcut(&mut self, a: Action, chord: Chord) {
        // Same scope as its built-in keys (editor-only actions stay so).
        let scope = Keymap::cua()
            .bindings()
            .iter()
            .find(|b| b.action == a)
            .map_or(Scope::Global, |b| b.scope);
        let previous = self.keymap.resolve(&[scope], chord).filter(|p| *p != a);
        let result = self
            .sources()
            .and_then(|src| src.set_binding(scope, chord, Some(a)));
        match result {
            Ok(()) => self.after_save(match previous {
                Some(p) => format!("{chord} → {} (was {})", a.title(), p.title()),
                None => format!("{chord} → {}", a.title()),
            }),
            Err(e) => self.fail(e),
        }
    }

    /// Removes every shortcut of `a`.
    fn unbind_action(&mut self, a: Action) {
        let scopes: Vec<(Scope, Chord)> = self
            .keymap
            .bindings()
            .iter()
            .filter(|b| b.action == a)
            .map(|b| (b.scope, b.chord))
            .collect();
        let result = self.sources().and_then(|src| {
            scopes
                .iter()
                .try_for_each(|(scope, chord)| src.set_binding(*scope, *chord, None))
        });
        match result {
            Ok(()) => self.after_save(format!("{}: no shortcut", a.title())),
            Err(e) => self.fail(e),
        }
    }

    fn commit_edit(&mut self, s: &SettingInfo) {
        let Some(text) = self.settings_ui.as_mut().and_then(|st| st.edit.take()) else {
            return;
        };
        match s.parse(&text) {
            Ok(v) => self.write_setting(s, Some(v)),
            Err(e) => {
                if let Some(st) = self.settings_ui.as_mut() {
                    st.edit = Some(text);
                    st.error = Some(e);
                }
            }
        }
    }

    // ----- navigation -----------------------------------------------------

    /// Moves the selection to the first selectable row from `from` going
    /// `dir` (±1), and keeps it visible.
    fn settings_select(&mut self, from: isize, dir: isize) {
        let rows = self.settings_rows();
        let height = layout(self.frame.area).list.h.max(1) as usize;
        let Some(st) = self.settings_ui.as_mut() else {
            return;
        };
        let n = rows.len() as isize;
        let mut i = from.clamp(0, (n - 1).max(0));
        while (0..n).contains(&i) && matches!(rows[i as usize], Row::Header(_)) {
            i += dir;
        }
        if !(0..n).contains(&i) {
            // Nothing selectable that way: keep the old row if it is valid.
            i = if (st.selected as isize) < n {
                st.selected as isize
            } else {
                0
            };
            while (0..n).contains(&i) && matches!(rows[i as usize], Row::Header(_)) {
                i += 1;
            }
        }
        st.selected = i.max(0) as usize;
        st.edit = None;
        st.capture = false;
        if st.selected < st.scroll + 1 {
            // Show the section title above the first row.
            st.scroll = st.selected.saturating_sub(1);
        } else if st.selected >= st.scroll + height {
            st.scroll = st.selected + 1 - height;
        }
    }

    fn settings_section(&mut self, section: usize) {
        if let Some(st) = self.settings_ui.as_mut() {
            st.section = section % SECTIONS.len();
            st.selected = 0;
            st.scroll = 0;
            st.error = None;
        }
        self.settings_select(0, 1);
    }

    fn settings_layer(&mut self, layer: Layer) {
        if let Some(st) = self.settings_ui.as_mut() {
            st.layer = layer;
            st.error = None;
        }
        let sel = self.settings_ui.as_ref().map_or(0, |s| s.selected);
        self.settings_select(sel as isize, 1);
    }

    /// Handles a key while the window is open. Always consumes it.
    pub(crate) fn settings_key(&mut self, key: KeyInput) {
        let rows = self.settings_rows();
        let Some(st) = self.settings_ui.as_ref() else {
            return;
        };
        let row = rows.get(st.selected).cloned();
        let c = key.chord;
        let plain = !c.mods.ctrl && !c.mods.alt;

        if st.capture {
            let Some(Row::Shortcut(a)) = row else { return };
            match c.key {
                Key::Esc if c.mods == Default::default() => {}
                Key::Backspace if c.mods == Default::default() => self.unbind_action(a),
                // A lone modifier never arrives; plain letters would break typing.
                Key::Char(_) if !c.mods.ctrl && !c.mods.alt => {
                    self.fail("Use Ctrl or Alt with a letter (or a function key)".into());
                    return;
                }
                _ => self.capture_shortcut(a, c),
            }
            if let Some(st) = self.settings_ui.as_mut() {
                st.capture = false;
            }
            return;
        }

        if st.edit.is_some() {
            let Some(Row::Setting(s)) = row else { return };
            match c.key {
                Key::Enter => self.commit_edit(&s),
                Key::Esc => {
                    if let Some(st) = self.settings_ui.as_mut() {
                        st.edit = None;
                        st.error = None;
                    }
                }
                Key::Backspace => {
                    if let Some(t) = self.settings_ui.as_mut().and_then(|st| st.edit.as_mut()) {
                        t.pop();
                    }
                }
                _ => {
                    if let (Some(ch), Some(t)) = (
                        key.text,
                        self.settings_ui.as_mut().and_then(|st| st.edit.as_mut()),
                    ) {
                        t.push(ch);
                    }
                }
            }
            return;
        }

        let selected = st.selected as isize;
        let section = st.section;
        let page = layout(self.frame.area).list.h.saturating_sub(1).max(1) as isize;
        match c.key {
            Key::Esc => {
                let st = self.settings_ui.as_mut().expect("open");
                if st.error.take().is_some() {
                } else if !st.query.is_empty() {
                    st.query.clear();
                    self.settings_select(0, 1);
                } else {
                    self.settings_ui = None;
                }
            }
            Key::Up => self.settings_select(selected - 1, -1),
            Key::Down => self.settings_select(selected + 1, 1),
            Key::PageUp => self.settings_select(selected - page, -1),
            Key::PageDown => self.settings_select(selected + page, 1),
            Key::Home if c.mods.ctrl => self.settings_select(0, 1),
            Key::End if c.mods.ctrl => self.settings_select(rows.len() as isize - 1, -1),
            Key::Tab if c.mods.shift => self.settings_section(section + SECTIONS.len() - 1),
            Key::Tab => self.settings_section(section + 1),
            Key::F(2) => {
                let next = match self.settings_ui.as_ref().map(|s| s.layer) {
                    Some(Layer::User) => Layer::Project,
                    _ => Layer::User,
                };
                self.settings_layer(next);
            }
            Key::Enter => {
                if let Some(r) = row {
                    self.activate_row(&r);
                }
            }
            Key::Char(' ')
                if plain
                    && self
                        .settings_ui
                        .as_ref()
                        .is_some_and(|s| s.query.is_empty()) =>
            {
                if let Some(r) = row {
                    self.activate_row(&r);
                }
            }
            Key::Left | Key::Right if plain => {
                let dir = if c.key == Key::Left { -1 } else { 1 };
                if let Some(Row::Setting(s)) = row {
                    self.step_setting(&s, dir);
                }
            }
            Key::Delete => {
                if let Some(r) = row {
                    self.reset_row(&r);
                }
            }
            Key::Backspace => {
                let st = self.settings_ui.as_mut().expect("open");
                st.query.pop();
                self.settings_select(0, 1);
            }
            _ => {
                if let (Some(ch), true) = (key.text, plain) {
                    let st = self.settings_ui.as_mut().expect("open");
                    st.query.push(ch);
                    st.scroll = 0;
                    self.settings_select(0, 1);
                }
            }
        }
    }

    /// Handles a click; one outside the window closes it.
    pub(crate) fn settings_click(&mut self, col: u16, row: u16) {
        let l = layout(self.frame.area);
        let inside = |r: Rect| col >= r.x && col < r.right() && row >= r.y && row < r.bottom();
        if !inside(l.outer) {
            self.settings_ui = None;
            return;
        }
        if inside(l.tabs[0]) {
            return self.settings_layer(Layer::User);
        }
        if inside(l.tabs[1]) {
            return self.settings_layer(Layer::Project);
        }
        if inside(l.sections) {
            let i = (row - l.sections.y) as usize;
            if i < SECTIONS.len() {
                self.settings_section(i);
            }
            return;
        }
        if inside(l.list) {
            let Some(st) = self.settings_ui.as_ref() else {
                return;
            };
            let i = st.scroll + (row - l.list.y) as usize;
            let rows = self.settings_rows();
            let Some(r) = rows.get(i).cloned() else {
                return;
            };
            if matches!(r, Row::Header(_)) {
                return;
            }
            let was = st.selected == i;
            self.settings_select(i as isize, 1);
            // A click on the value changes it (like Enter).
            if col >= l.value_x || was {
                self.activate_row(&r);
            }
        }
    }

    /// Wheel over the window scrolls the list.
    pub(crate) fn settings_scroll(&mut self, delta: isize) {
        let n = self.settings_rows().len();
        let h = layout(self.frame.area).list.h as usize;
        if let Some(st) = self.settings_ui.as_mut() {
            let max = n.saturating_sub(h);
            st.scroll = (st.scroll as isize + delta * 3).clamp(0, max as isize) as usize;
        }
    }

    /// Opens the TOML file of `layer` in an editor (creating it, commented).
    pub(crate) fn open_settings_file(&mut self, layer: Layer) {
        let path = match self
            .sources()
            .map(|s| s.path(layer).map(|p| p.to_path_buf()))
        {
            Ok(Some(p)) => p,
            Ok(None) => return self.warn("No user config location (set HOME or XDG_CONFIG_HOME)"),
            Err(e) => return self.warn(e),
        };
        if !path.exists() {
            let header =
                "# clycody settings — see docs/config.md, or open the settings window (Ctrl+,)\n";
            let made = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, header));
            if let Err(e) = made {
                return self.warn(format!("{}: {e}", path.display()));
            }
        }
        self.settings_ui = None;
        if let Err(e) = self.open_path(&path) {
            self.warn(e);
        }
    }
}
