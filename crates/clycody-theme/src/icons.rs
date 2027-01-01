//! File and folder icons (the `icons` section of a theme).

use std::collections::HashMap;

use serde_json::{Map, Value};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::Color;

/// Widest icon, in terminal columns.
const MAX_WIDTH: usize = 2;
/// Fields of the `icons` section holding many icons.
const GROUPS: [&str; 4] = ["extensions", "names", "folders", "actions"];
/// Fields holding one icon.
const SINGLES: [&str; 3] = ["file", "folder", "folderOpen"];

/// One icon.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Icon {
    /// Glyph for terminals with a Nerd Font. Empty: no icon.
    pub nerd: String,
    /// Glyph for any other font. Empty: no icon.
    pub unicode: String,
    /// Colour; `None` keeps the colour of the text next to it.
    pub fg: Option<Color>,
}

/// Every icon of a theme.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Icons {
    file: Icon,
    folder: Icon,
    folder_open: Icon,
    /// Keys are lowercase, without the leading dot.
    extensions: HashMap<String, Icon>,
    names: HashMap<String, Icon>,
    folders: HashMap<String, Icon>,
    actions: HashMap<String, Icon>,
}

impl Icons {
    /// Icon of a file: by its whole name, else by its longest known
    /// extension (`a.test.ts`: `test.ts`, then `ts`), else the generic one.
    pub fn file(&self, name: &str) -> &Icon {
        let name = name.to_lowercase();
        self.names
            .get(&name)
            .or_else(|| {
                name.match_indices('.')
                    .find_map(|(i, _)| self.extensions.get(&name[i + 1..]))
            })
            .unwrap_or(&self.file)
    }

    /// Icon of a folder: by its name, else the generic open or closed one.
    pub fn folder(&self, name: &str, open: bool) -> &Icon {
        let generic = if open {
            &self.folder_open
        } else {
            &self.folder
        };
        self.folders.get(&name.to_lowercase()).unwrap_or(generic)
    }

    /// Icon of a quick action of the command center, if it has one.
    pub fn action(&self, name: &str) -> Option<&Icon> {
        self.actions.get(name)
    }

    /// Every file and folder icon.
    pub fn iter(&self) -> impl Iterator<Item = &Icon> {
        [&self.file, &self.folder, &self.folder_open]
            .into_iter()
            .chain(self.extensions.values())
            .chain(self.names.values())
            .chain(self.folders.values())
    }
}

/// An icon as written: absent fields are inherited.
#[derive(Debug, Clone, Default)]
struct Partial {
    nerd: Option<String>,
    unicode: Option<String>,
    fg: Option<Color>,
}

impl Partial {
    fn over(self, base: &Partial) -> Partial {
        Partial {
            nerd: self.nerd.or_else(|| base.nerd.clone()),
            unicode: self.unicode.or_else(|| base.unicode.clone()),
            fg: self.fg.or(base.fg),
        }
    }

    fn finish(self) -> Icon {
        Icon {
            nerd: self.nerd.unwrap_or_default(),
            unicode: self.unicode.unwrap_or_default(),
            fg: self.fg,
        }
    }
}

/// Checks the shape of an `icons` section. Returns warnings for unknown fields.
pub(crate) fn check(icons: &Map<String, Value>) -> Result<Vec<String>, String> {
    for group in GROUPS {
        if icons.get(group).is_some_and(|v| !v.is_object()) {
            return Err(format!("\"icons.{group}\" must be an object"));
        }
    }
    Ok(icons
        .keys()
        .filter(|k| !GROUPS.contains(&k.as_str()) && !SINGLES.contains(&k.as_str()))
        .map(|k| format!("icons.{k} is not supported by this version (ignored)"))
        .collect())
}

/// `(group, keys, icon)` of everything in a section.
fn entries(layer: &Map<String, Value>) -> Vec<(&'static str, &str, &Value)> {
    let mut out = Vec::new();
    for single in SINGLES {
        out.extend(layer.get(single).map(|v| (single, "", v)));
    }
    for group in GROUPS {
        let icons = layer.get(group).and_then(Value::as_object);
        out.extend(
            icons
                .into_iter()
                .flatten()
                .map(|(k, v)| (group, k.as_str(), v)),
        );
    }
    out
}

/// Merges `layers` (root first). `color` resolves a colour value; problems
/// go to `warn` and leave the inherited icon.
pub(crate) fn resolve<'a>(
    layers: impl Iterator<Item = &'a Map<String, Value>>,
    color: impl Fn(&Value) -> Result<Color, String>,
    mut warn: impl FnMut(String),
) -> Icons {
    let mut merged: HashMap<(&str, String), Partial> = HashMap::new();
    for (group, keys, value) in layers.flat_map(entries) {
        let icon = match parse(value, &color) {
            Ok(icon) => icon,
            Err(e) => {
                let dot = if keys.is_empty() { "" } else { "." };
                warn(format!("icons.{group}{dot}{keys}: {e}"));
                continue;
            }
        };
        // One entry can serve several names: "yaml, yml".
        for key in keys.split(',') {
            let key = key.trim();
            let key = match group {
                "extensions" => key.strip_prefix('.').unwrap_or(key),
                _ => key,
            };
            let slot = merged.entry((group, key.to_lowercase())).or_default();
            *slot = icon.clone().over(slot);
        }
    }
    let mut single = |k| merged.remove(&(k, String::new())).unwrap_or_default();
    let file = single("file");
    let folder = single("folder");
    let folder_open = single("folderOpen").over(&folder);
    let bare = Partial::default();
    let mut icons = Icons::default();
    for ((group, key), icon) in merged {
        let (map, generic) = match group {
            "extensions" => (&mut icons.extensions, &file),
            "names" => (&mut icons.names, &file),
            "actions" => (&mut icons.actions, &bare),
            _ => (&mut icons.folders, &folder),
        };
        map.insert(key, icon.over(generic).finish());
    }
    icons.file = file.finish();
    icons.folder = folder.finish();
    icons.folder_open = folder_open.finish();
    icons
}

/// A bare string is the glyph for every font.
fn parse(v: &Value, color: impl Fn(&Value) -> Result<Color, String>) -> Result<Partial, String> {
    let fields = match v {
        Value::String(_) => {
            let g = glyph(v)?;
            return Ok(Partial {
                nerd: Some(g.clone()),
                unicode: Some(g),
                fg: None,
            });
        }
        Value::Object(m) => m,
        _ => return Err("an icon must be a string or an object".into()),
    };
    let mut icon = Partial::default();
    for (k, v) in fields {
        match k.as_str() {
            "nerd" => icon.nerd = Some(glyph(v)?),
            "unicode" => icon.unicode = Some(glyph(v)?),
            "fg" => icon.fg = Some(color(v)?),
            other => return Err(format!("unknown field \"{other}\"")),
        }
    }
    Ok(icon)
}

fn glyph(v: &Value) -> Result<String, String> {
    let s = v.as_str().ok_or("an icon must be a string")?;
    // Control characters would reach the terminal; zero-width text would
    // break the layout.
    let control = s.chars().any(|c| c.width().is_none());
    if control || (!s.is_empty() && s.width() == 0) {
        return Err("an icon must be a visible character".into());
    }
    if s.width() > MAX_WIDTH {
        return Err(format!("\"{s}\" is too wide (at most {MAX_WIDTH} columns)"));
    }
    Ok(s.to_string())
}
