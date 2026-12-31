//! Colour themes: finding them, applying the configured one, reloading a
//! theme file while it is edited, and starting a new one.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use clycody_config::{IconSet, Layer, SettingValue, TrueColor};
use clycody_theme::{Color, Style, ThemeInfo, ThemeSet};

use crate::app::App;
use crate::theme::{self, Glyphs};

/// How often the active theme's file is checked for changes.
const THEME_POLL: Duration = Duration::from_secs(1);

/// The theme on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedTheme {
    /// Id.
    pub id: String,
    /// True colour was used.
    pub truecolor: bool,
    /// Icon glyphs in use.
    pub glyphs: Glyphs,
    /// File and its modification time, for user themes.
    pub file: Option<(PathBuf, Option<SystemTime>)>,
}

/// Whether the terminal says it shows 24-bit colour.
pub(crate) fn env_truecolor() -> bool {
    let var = |n: &str| std::env::var(n).unwrap_or_default().to_lowercase();
    let colorterm = var("COLORTERM");
    if colorterm.contains("truecolor") || colorterm.contains("24bit") {
        return true;
    }
    let program = var("TERM_PROGRAM");
    if ["iterm.app", "wezterm", "vscode", "ghostty", "clycody"].contains(&program.as_str()) {
        return true;
    }
    let term = var("TERM");
    ["kitty", "alacritty", "foot", "ghostty", "wezterm", "direct"]
        .iter()
        .any(|t| term.contains(t))
}

/// Whether the terminal draws Nerd Font glyphs with any font, because it
/// ships them. There is no way to ask which font a terminal uses.
pub(crate) fn env_nerd_font() -> bool {
    let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
    ["ghostty", "wezterm"].contains(&program.to_lowercase().as_str())
}

fn mtime(path: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn color_json(c: Color) -> serde_json::Value {
    match c {
        Color::Default => "default".into(),
        Color::Indexed(i) => i.into(),
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}").into(),
    }
}

fn style_json(s: Style) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    if let Some(c) = s.fg {
        m.insert("fg".into(), color_json(c));
    }
    if let Some(c) = s.bg {
        m.insert("bg".into(), color_json(c));
    }
    for (name, flag) in [
        ("bold", s.bold),
        ("italic", s.italic),
        ("underline", s.underline),
    ] {
        if let Some(f) = flag {
            m.insert(name.into(), f.into());
        }
    }
    serde_json::Value::Object(m)
}

impl App {
    /// Folder of user themes: `themes/` next to the user config file.
    pub fn themes_dir(&self) -> Option<PathBuf> {
        let user = match &self.config_sources {
            Some(src) => src.path(Layer::User).map(PathBuf::from),
            None => clycody_config::user_config_path(|n| std::env::var_os(n)),
        };
        Some(user?.parent()?.join("themes"))
    }

    /// Every theme available, sorted by id.
    pub fn theme_list(&self) -> Vec<ThemeInfo> {
        self.themes.list()
    }

    /// Display name of theme `id`.
    pub fn theme_name(&self, id: &str) -> String {
        self.theme_list()
            .into_iter()
            .find(|t| t.id == id)
            .map_or_else(|| id.to_string(), |t| t.name)
    }

    fn wants_truecolor(&self) -> bool {
        match self.settings().appearance.true_color {
            TrueColor::Auto => self.env_truecolor,
            TrueColor::On => true,
            TrueColor::Off => false,
        }
    }

    fn wanted_glyphs(&self) -> Glyphs {
        match self.settings().appearance.icons {
            IconSet::Auto if self.env_nerd_font => Glyphs::Nerd,
            IconSet::Auto | IconSet::Unicode => Glyphs::Unicode,
            IconSet::Nerd => Glyphs::Nerd,
            IconSet::Off => Glyphs::Off,
        }
    }

    /// Scans the themes folder again and re-applies the configured theme.
    pub fn reload_themes(&mut self) {
        self.themes = ThemeSet::load(self.themes_dir().as_deref());
        self.applied_theme = None;
        self.apply_theme();
        if !self.themes.errors.is_empty() {
            self.warn(self.themes.errors.join(" · "));
        }
    }

    /// Applies `appearance.theme` if it is not the one on screen. Problems
    /// go to the status bar; an unusable theme falls back to `dark`.
    pub(crate) fn apply_theme(&mut self) {
        let id = self.settings().appearance.theme.clone();
        let truecolor = self.wants_truecolor();
        let glyphs = self.wanted_glyphs();
        if self
            .applied_theme
            .as_ref()
            .is_some_and(|t| t.id == id && t.truecolor == truecolor && t.glyphs == glyphs)
        {
            return;
        }
        let (theme, warnings) = match self.themes.resolve(&id) {
            Ok(ok) => ok,
            Err(e) => {
                self.warn(format!("Theme: {e} — using dark"));
                match self.themes.resolve("dark") {
                    Ok(ok) => ok,
                    Err(e) => return self.warn(format!("Theme: {e}")),
                }
            }
        };
        theme::install(&theme, truecolor, glyphs);
        // Renderings with baked-in colours must be redone.
        for p in self.previews.values_mut() {
            p.cache = None;
        }
        if !warnings.is_empty() {
            let n = warnings.len();
            self.warn(format!(
                "Theme {}: {n} problem{}: {}",
                theme.name,
                if n == 1 { "" } else { "s" },
                warnings.join(" · ")
            ));
        }
        let file = theme.path.clone().map(|p| {
            let t = mtime(&p);
            (p, t)
        });
        self.applied_theme = Some(AppliedTheme {
            id: theme.id,
            truecolor,
            glyphs,
            file,
        });
    }

    /// Reloads the active theme when its file changed (checked once a
    /// second). Returns whether it did.
    pub(crate) fn check_theme_file(&mut self, now: Instant) -> bool {
        if now.duration_since(self.theme_checked) < THEME_POLL {
            return false;
        }
        self.theme_checked = now;
        let Some((path, seen)) = self.applied_theme.as_ref().and_then(|t| t.file.clone()) else {
            return false;
        };
        if mtime(&path) == seen {
            return false;
        }
        self.reload_themes();
        // Keep the theme's own problems on screen.
        if !self.status.as_ref().is_some_and(|s| s.warn) {
            self.info(format!("Theme reloaded from {}", path.display()));
        }
        true
    }

    /// Writes a new theme file that extends the current theme, switches to
    /// it and opens it: edits show up as soon as the file is saved.
    pub(crate) fn new_theme_file(&mut self) {
        let Some(dir) = self.themes_dir() else {
            return self.warn("No config folder (set HOME or XDG_CONFIG_HOME)");
        };
        let current = self.settings().appearance.theme.clone();
        let (theme, _) = match self.themes.resolve(&current) {
            Ok(ok) => ok,
            Err(e) => return self.warn(e),
        };
        let (mut id, mut n) = ("my-theme".to_string(), 1);
        while dir.join(format!("{id}.json")).exists() || self.themes.contains(&id) {
            n += 1;
            id = format!("my-theme-{n}");
        }
        let mut styles = serde_json::Map::new();
        for token in [
            "editor",
            "statusBar",
            "syntax.keyword",
            "syntax.string",
            "syntax.comment",
        ] {
            styles.insert(token.into(), style_json(theme.style(token)));
        }
        let doc = serde_json::json!({
            "$schema": "https://raw.githubusercontent.com/devscafecommunity/clycody/main/docs/theme.schema.json",
            "name": if n == 1 { "My Theme".to_string() } else { format!("My Theme {n}") },
            "extends": current,
            "description": format!("Starts as {}; change any token below (the list is in docs/themes.md). Saved changes show at once.", theme.name),
            "palette": {},
            "styles": styles,
            "icons": { "extensions": {}, "names": {}, "folders": {} },
        });
        let path = dir.join(format!("{id}.json"));
        let text = serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n";
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, text)) {
            return self.warn(format!("{}: {e}", path.display()));
        }
        self.themes = ThemeSet::load(Some(&dir));
        let saved = self.config_sources.as_ref().map(|src| {
            src.set(
                Layer::User,
                "appearance.theme",
                Some(&SettingValue::Text(id.clone())),
            )
        });
        match saved {
            Some(Ok(())) => {
                if let Some(src) = self.config_sources.as_ref() {
                    let loaded = src.load();
                    self.reload_config(loaded);
                }
            }
            Some(Err(e)) => self.warn(e),
            None => {}
        }
        self.settings_ui = None;
        if let Err(e) = self.open_path(&path) {
            return self.warn(e);
        }
        self.info(format!("New theme {id}: edit and save to see it"));
    }

    /// The theme after (`dir` > 0) or before the configured one.
    pub(crate) fn next_theme(&self, dir: i64) -> String {
        let list = self.theme_list();
        let current = &self.settings().appearance.theme;
        let i = list.iter().position(|t| &t.id == current).unwrap_or(0) as i64;
        let n = list.len().max(1) as i64;
        list.get(((i + dir).rem_euclid(n)) as usize)
            .map_or_else(|| "dark".into(), |t| t.id.clone())
    }
}
