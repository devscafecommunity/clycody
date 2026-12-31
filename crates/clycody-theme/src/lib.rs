//! clycody-theme: theme files.
//!
//! A theme is a JSON file (see `docs/themes.md` and `docs/theme.schema.json`):
//!
//! ```json
//! {
//!   "name": "My Theme",
//!   "type": "dark",
//!   "extends": "dracula",
//!   "palette": { "accent": "#ff79c6" },
//!   "styles": {
//!     "statusBar": { "fg": "#ffffff", "bg": "$accent" },
//!     "syntax.keyword": { "fg": "$accent", "bold": true },
//!     "syntax.string": "#f1fa8c"
//!   },
//!   "icons": { "extensions": { "rs": { "unicode": "R", "fg": "$accent" } } },
//!   "terminal": { "ansi": ["#21222c", "#ff5555", "..."] }
//! }
//! ```
//!
//! - **Tokens** are dotted names; a missing token falls back to its parent
//!   (`syntax.keyword.control` → `syntax.keyword`), so new, finer tokens never
//!   break old themes. [`TOKENS`] lists the ones clycody draws today.
//! - **`extends`** inherits another theme (built-in or user); without it a
//!   theme inherits the built-in `dark` or `light`, by its `type`. Palettes
//!   merge too, so changing one palette entry of a parent recolours
//!   everything that refers to it.
//! - **Unknown sections and tokens** are reported as warnings, never errors,
//!   so a theme written for a newer clycody still loads.
//!
//! The crate is pure apart from reading theme files; the UI converts
//! [`Style`] into its own types.

mod builtin;
mod color;
mod icons;
mod tokens;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub use color::{Color, rgb_to_256};
pub use icons::{Icon, Icons};
pub use tokens::TOKENS;

/// Light or dark: what a theme inherits from when it extends nothing, and
/// a hint for what follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// Dark background.
    #[default]
    Dark,
    /// Light background.
    Light,
}

/// Colours and text attributes of one token. `None` leaves the value of
/// whatever is drawn underneath.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Text colour.
    pub fg: Option<Color>,
    /// Background.
    pub bg: Option<Color>,
    /// Bold.
    pub bold: Option<bool>,
    /// Dim.
    pub dim: Option<bool>,
    /// Italic.
    pub italic: Option<bool>,
    /// Underlined.
    pub underline: Option<bool>,
    /// Foreground and background swapped.
    pub reversed: Option<bool>,
}

impl Style {
    /// `self` with `over`'s set fields on top.
    pub fn patch(self, over: Style) -> Style {
        Style {
            fg: over.fg.or(self.fg),
            bg: over.bg.or(self.bg),
            bold: over.bold.or(self.bold),
            dim: over.dim.or(self.dim),
            italic: over.italic.or(self.italic),
            underline: over.underline.or(self.underline),
            reversed: over.reversed.or(self.reversed),
        }
    }
}

/// A theme ready to draw with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Id (file name without `.json`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Light or dark.
    pub kind: Kind,
    /// Every token set by the theme or its parents.
    pub styles: HashMap<String, Style>,
    /// The terminal's 16 ANSI colours, when the theme sets them.
    pub ansi: [Option<Color>; 16],
    /// File and folder icons.
    pub icons: Icons,
    /// File it came from (`None`: built in).
    pub path: Option<PathBuf>,
}

impl Theme {
    /// An icon's colour: a colour value or the name of a token.
    fn color(&self, v: &Value, palette: &Map<String, Value>) -> Result<Color, String> {
        match v.as_str() {
            Some(token) if known_token(token) => Ok(self.style(token).fg.unwrap_or(Color::Default)),
            _ => color::parse(v, palette),
        }
    }

    /// Style of `token`, falling back to its parents (`a.b.c` → `a.b` → `a`).
    pub fn style(&self, token: &str) -> Style {
        let mut t = token;
        loop {
            if let Some(s) = self.styles.get(t) {
                return *s;
            }
            match t.rfind('.') {
                Some(i) => t = &t[..i],
                None => return Style::default(),
            }
        }
    }
}

/// A theme file, not yet resolved.
#[derive(Debug, Clone)]
struct Source {
    name: String,
    kind: Option<Kind>,
    extends: Option<String>,
    palette: Map<String, Value>,
    styles: Map<String, Value>,
    ansi: Option<Vec<Value>>,
    icons: Map<String, Value>,
    path: Option<PathBuf>,
    warnings: Vec<String>,
}

/// Entry of [`ThemeSet::list`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    /// Id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Shipped with clycody.
    pub builtin: bool,
}

/// Every available theme: the built-in ones and those in a folder.
#[derive(Debug, Clone, Default)]
pub struct ThemeSet {
    sources: BTreeMap<String, Source>,
    /// Icons under every theme.
    base_icons: Map<String, Value>,
    /// Theme files that could not be read or parsed.
    pub errors: Vec<String>,
}

/// Id of a theme file: its name without `.json`, lowercase.
pub fn theme_id(path: &Path) -> Option<String> {
    (path.extension()? == "json")
        .then(|| path.file_stem().map(|s| s.to_string_lossy().to_lowercase()))?
}

impl ThemeSet {
    /// The built-in themes only.
    pub fn builtin() -> Self {
        let mut set = Self::default();
        for (id, text) in builtin::THEMES {
            match parse(text, None) {
                Ok(src) => {
                    set.sources.insert((*id).to_string(), src);
                }
                Err(e) => set.errors.push(format!("built-in theme {id}: {e}")),
            }
        }
        match parse(builtin::ICONS, None) {
            Ok(src) => set.base_icons = src.icons,
            Err(e) => set.errors.push(format!("built-in icons: {e}")),
        }
        set
    }

    /// Built-in themes plus the `*.json` files in `dir` (a file with a
    /// built-in id replaces it).
    pub fn load(dir: Option<&Path>) -> Self {
        let mut set = Self::builtin();
        let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) else {
            return set;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let Some(id) = theme_id(&path) else { continue };
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| parse(&text, Some(path.clone())));
            match parsed {
                Ok(src) => {
                    set.sources.insert(id, src);
                }
                Err(e) => set.errors.push(format!("{}: {e}", path.display())),
            }
        }
        set
    }

    /// Adds (or replaces) theme `id` from JSON text.
    pub fn add(&mut self, id: &str, text: &str) -> Result<(), String> {
        let src = parse(text, None)?;
        self.sources.insert(id.to_lowercase(), src);
        Ok(())
    }

    /// Available themes, sorted by id.
    pub fn list(&self) -> Vec<ThemeInfo> {
        self.sources
            .iter()
            .map(|(id, s)| ThemeInfo {
                id: id.clone(),
                name: s.name.clone(),
                builtin: s.path.is_none(),
            })
            .collect()
    }

    /// Whether theme `id` exists.
    pub fn contains(&self, id: &str) -> bool {
        self.sources.contains_key(&id.to_lowercase())
    }

    /// Resolves theme `id`: inheritance, palette references and fallbacks.
    /// Returns it with the warnings of every file involved.
    pub fn resolve(&self, id: &str) -> Result<(Theme, Vec<String>), String> {
        let id = id.to_lowercase();
        // The chain from the theme up to its root.
        let mut chain: Vec<(&str, &Source)> = Vec::new();
        let mut next = Some(id.clone());
        while let Some(cur) = next {
            if chain.iter().any(|(c, _)| *c == cur) {
                let names: Vec<&str> = chain.iter().map(|(c, _)| *c).collect();
                return Err(format!(
                    "themes extend each other in a loop: {} → {cur}",
                    names.join(" → ")
                ));
            }
            let (key, src) =
                self.sources
                    .get_key_value(&cur)
                    .ok_or_else(|| match chain.last() {
                        Some((child, _)) => format!("theme {child} extends unknown theme {cur}"),
                        None => format!("unknown theme {cur}"),
                    })?;
            chain.push((key.as_str(), src));
            next = match (&src.extends, src.kind) {
                (Some(parent), _) => Some(parent.to_lowercase()),
                // Built-in bases end the chain.
                (None, _) if key == "dark" || key == "light" => None,
                (None, Some(Kind::Light)) => Some("light".into()),
                (None, _) => Some("dark".into()),
            };
        }
        let top = chain[0].1;
        let kind = chain.iter().find_map(|(_, s)| s.kind).unwrap_or_default();
        let mut warnings: Vec<String> = Vec::new();
        for (_, s) in &chain {
            warnings.extend(s.warnings.iter().cloned());
        }
        // Root first, so children override.
        let mut palette: Map<String, Value> = Map::new();
        let mut raw: Vec<(&str, &Value)> = Vec::new();
        let mut ansi: Option<&Vec<Value>> = None;
        for (_, s) in chain.iter().rev() {
            palette.extend(s.palette.iter().map(|(k, v)| (k.clone(), v.clone())));
            raw.extend(s.styles.iter().map(|(k, v)| (k.as_str(), v)));
            ansi = s.ansi.as_ref().or(ansi);
        }
        let mut styles: HashMap<String, Style> = HashMap::new();
        for (token, value) in raw {
            match parse_style(value, &palette) {
                Ok(s) => {
                    let base = styles.get(token).copied().unwrap_or_default();
                    styles.insert(token.to_string(), base.patch(s));
                }
                Err(e) => warnings.push(format!("{}: {token}: {e}", top.name)),
            }
        }
        let mut colors = [None; 16];
        if let Some(list) = ansi {
            for (i, v) in list.iter().take(16).enumerate() {
                match color::parse(v, &palette) {
                    Ok(c) => colors[i] = Some(c),
                    Err(e) => warnings.push(format!("{}: terminal.ansi[{i}]: {e}", top.name)),
                }
            }
        }
        let mut theme = Theme {
            id,
            name: top.name.clone(),
            kind,
            styles,
            ansi: colors,
            icons: Icons::default(),
            path: top.path.clone(),
        };
        let layers = chain.iter().rev().map(|(_, s)| &s.icons);
        theme.icons = icons::resolve(
            std::iter::once(&self.base_icons).chain(layers),
            |v| theme.color(v, &palette),
            |e| warnings.push(format!("{}: {e}", top.name)),
        );
        warnings.dedup();
        Ok((theme, warnings))
    }
}

/// Whether `token` is drawn by clycody (itself or a parent of it).
fn known_token(token: &str) -> bool {
    let mut t = token;
    loop {
        if TOKENS.iter().any(|(k, _)| *k == t) {
            return true;
        }
        match t.rfind('.') {
            Some(i) => t = &t[..i],
            None => return false,
        }
    }
}

/// Parses a theme file. Errors are fatal; questionable content becomes warnings.
fn parse(text: &str, path: Option<PathBuf>) -> Result<Source, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| format!("line {}, column {}: {e}", e.line(), e.column()))?;
    let Value::Object(mut obj) = value else {
        return Err("a theme must be a JSON object".into());
    };
    let mut warnings = Vec::new();
    let name = match obj.remove("name") {
        Some(Value::String(s)) if !s.trim().is_empty() => s,
        Some(_) => return Err("\"name\" must be a non-empty string".into()),
        None => return Err("missing \"name\"".into()),
    };
    let kind = match obj.remove("type") {
        None => None,
        Some(Value::String(s)) if s == "dark" => Some(Kind::Dark),
        Some(Value::String(s)) if s == "light" => Some(Kind::Light),
        Some(_) => return Err("\"type\" must be \"dark\" or \"light\"".into()),
    };
    let extends = match obj.remove("extends") {
        None => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err("\"extends\" must be a theme name".into()),
    };
    let object = |v: Option<Value>, what: &str| match v {
        None => Ok(Map::new()),
        Some(Value::Object(m)) => Ok(m),
        Some(_) => Err(format!("\"{what}\" must be an object")),
    };
    let palette = object(obj.remove("palette"), "palette")?;
    let styles = object(obj.remove("styles"), "styles")?;
    for token in styles.keys() {
        if !known_token(token) {
            warnings.push(format!("{name}: unknown token {token} (ignored)"));
        }
    }
    let ansi = match object(obj.remove("terminal"), "terminal")?.remove("ansi") {
        None => None,
        Some(Value::Array(a)) if a.len() == 16 => Some(a),
        Some(_) => return Err("\"terminal.ansi\" must list 16 colours".into()),
    };
    let icons = object(obj.remove("icons"), "icons")?;
    warnings.extend(icons::check(&icons)?.iter().map(|w| format!("{name}: {w}")));
    obj.remove("$schema");
    obj.remove("version");
    obj.remove("author");
    obj.remove("description");
    for key in obj.keys() {
        warnings.push(format!(
            "{name}: section \"{key}\" is not supported by this version (ignored)"
        ));
    }
    Ok(Source {
        name,
        kind,
        extends,
        palette,
        styles,
        ansi,
        icons,
        path,
        warnings,
    })
}

fn parse_style(v: &Value, palette: &Map<String, Value>) -> Result<Style, String> {
    let Value::Object(m) = v else {
        // A bare colour sets the text colour.
        return Ok(Style {
            fg: Some(color::parse(v, palette)?),
            ..Style::default()
        });
    };
    let mut s = Style::default();
    for (k, v) in m {
        let flag = || {
            v.as_bool()
                .ok_or_else(|| format!("\"{k}\" must be true or false"))
        };
        match k.as_str() {
            "fg" => s.fg = Some(color::parse(v, palette)?),
            "bg" => s.bg = Some(color::parse(v, palette)?),
            "bold" => s.bold = Some(flag()?),
            "dim" => s.dim = Some(flag()?),
            "italic" => s.italic = Some(flag()?),
            "underline" => s.underline = Some(flag()?),
            "reversed" => s.reversed = Some(flag()?),
            other => return Err(format!("unknown field \"{other}\"")),
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests;
