//! Every setting described in one place, so the settings window can list,
//! explain, validate and edit them, and comment-preserving edits of the
//! config files.

use std::fs;
use std::path::{Path, PathBuf};

use clycody_layout::{Action, Chord, Scope};
use clycody_lsp::{LINTERS, SERVERS};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use crate::sources::{ConfigSources, parse, read};
use crate::{Config, FoldMode};

/// Default delay between an edit and `didChange`.
pub const DEFAULT_LSP_DEBOUNCE_MS: i64 = 120;

/// What kind of value a setting holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    /// On / off.
    Bool,
    /// Whole number in `min..=max`.
    Int {
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
    },
    /// One of a fixed set of words.
    Choice(&'static [&'static str]),
    /// Free text.
    Text,
    /// List of words (edited as space-separated text).
    List,
    /// A colour theme id; the UI offers the themes it found.
    Theme,
}

/// A setting's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    /// On / off.
    Bool(bool),
    /// Number.
    Int(i64),
    /// Text or choice.
    Text(String),
    /// List of words.
    List(Vec<String>),
}

impl SettingValue {
    /// Short display form.
    pub fn display(&self) -> String {
        match self {
            Self::Bool(b) => if *b { "on" } else { "off" }.into(),
            Self::Int(n) => n.to_string(),
            Self::Text(t) => t.clone(),
            Self::List(l) => l.join(" "),
        }
    }

    fn to_item(&self) -> Item {
        match self {
            Self::Bool(b) => value(*b),
            Self::Int(n) => value(*n),
            Self::Text(t) => value(t.as_str()),
            Self::List(l) => value(l.iter().map(String::as_str).collect::<toml_edit::Array>()),
        }
    }

    fn from_item(item: &Item, kind: &SettingKind) -> Option<Self> {
        let v = item.as_value()?;
        Some(match kind {
            SettingKind::Bool => Self::Bool(v.as_bool()?),
            SettingKind::Int { .. } => Self::Int(v.as_integer()?),
            SettingKind::Choice(_) | SettingKind::Text | SettingKind::Theme => {
                Self::Text(v.as_str()?.to_string())
            }
            SettingKind::List => Self::List(
                v.as_array()?
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
            ),
        })
    }
}

/// Description of one setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingInfo {
    /// Dotted key, as in the TOML file (`editor.tab_size`).
    pub key: String,
    /// Group shown in the settings window.
    pub category: &'static str,
    /// Short title.
    pub title: String,
    /// One or two sentences.
    pub description: String,
    /// Value type and limits.
    pub kind: SettingKind,
    /// A project config may set it (it neither runs programs nor binds keys).
    pub project_safe: bool,
}

impl SettingInfo {
    /// Parses `text` typed by the user for this setting.
    pub fn parse(&self, text: &str) -> Result<SettingValue, String> {
        let text = text.trim();
        match &self.kind {
            SettingKind::Bool => match text {
                "true" | "on" | "yes" => Ok(SettingValue::Bool(true)),
                "false" | "off" | "no" => Ok(SettingValue::Bool(false)),
                _ => Err("expected on or off".into()),
            },
            SettingKind::Int { min, max } => match text.parse::<i64>() {
                Ok(n) if (*min..=*max).contains(&n) => Ok(SettingValue::Int(n)),
                _ => Err(format!("expected a whole number from {min} to {max}")),
            },
            SettingKind::Choice(options) => options
                .iter()
                .find(|o| **o == text)
                .map(|o| SettingValue::Text((*o).to_string()))
                .ok_or_else(|| format!("expected one of: {}", options.join(", "))),
            SettingKind::Theme => {
                let ok = !text.is_empty()
                    && text
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if ok {
                    Ok(SettingValue::Text(text.to_lowercase()))
                } else {
                    Err("a theme name has only letters, digits, - and _".into())
                }
            }
            SettingKind::Text if text.is_empty() => Err("cannot be empty".into()),
            SettingKind::Text => Ok(SettingValue::Text(text.to_string())),
            SettingKind::List => Ok(SettingValue::List(
                text.split_whitespace().map(str::to_string).collect(),
            )),
        }
    }
}

/// Every setting, in display order.
pub fn settings() -> Vec<SettingInfo> {
    let s = |key: &str, category, title: &str, description: &str, kind, project_safe| SettingInfo {
        key: key.into(),
        category,
        title: title.into(),
        description: description.into(),
        kind,
        project_safe,
    };
    let int = |min, max| SettingKind::Int { min, max };
    let mut out = vec![
        s(
            "appearance.theme",
            "Appearance",
            "Color Theme",
            "Colours of the whole editor: the built-in themes plus every .json file in the themes folder next to your config. ←/→ previews them.",
            SettingKind::Theme,
            true,
        ),
        s(
            "appearance.true_color",
            "Appearance",
            "True Color",
            "Send 24-bit colours to the terminal. auto asks the environment; off uses the nearest of the 256 standard colours (for older terminals and tmux without RGB).",
            SettingKind::Choice(&["auto", "on", "off"]),
            true,
        ),
        s(
            "appearance.icons",
            "Appearance",
            "File Icons",
            "Icons in the explorer, tabs and file palette. nerd needs a Nerd Font in your terminal (nerdfonts.com); unicode works with most fonts; auto picks nerd where the terminal includes the glyphs (Ghostty, WezTerm). Themes can change the icons.",
            SettingKind::Choice(&["auto", "nerd", "unicode", "off"]),
            true,
        ),
        s(
            "editor.tab_size",
            "Editor",
            "Tab Size",
            "Display width of a tab character and the size of one indent step.",
            int(1, 16),
            true,
        ),
        s(
            "editor.insert_spaces",
            "Editor",
            "Insert Spaces",
            "Tab inserts spaces instead of a tab character.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.auto_complete",
            "Editor",
            "Suggestions While Typing",
            "Open the completion list as you type. When off, only Ctrl+Space opens it.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.minimap",
            "Editor",
            "Minimap",
            "Miniature of the file at the right of the editor, to click or drag. Panes narrower than 80 columns do not show it.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.auto_close",
            "Editor",
            "Close Brackets, Quotes and Tags",
            "Typing the first half adds the second. Typing the second steps over it, Backspace in an empty pair deletes both, and with text selected the pair goes around it.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.detect_indent",
            "Editor",
            "Detect Indentation",
            "Indent each file as it already is. New files get what their language usually has: tabs in Go, 2 spaces in JavaScript, JSON, YAML, HTML, CSS and Ruby. Everywhere else, and when off, Tab Size applies.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.indent_guides",
            "Editor",
            "Indentation Guides",
            "Vertical lines that show the indentation. The one of the block with the cursor stands out.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.bracket_colors",
            "Editor",
            "Bracket Colors",
            "Each level of (), [] and {} in its own colour, and those without a pair marked as errors. The pair at the cursor is always highlighted.",
            SettingKind::Bool,
            true,
        ),
        s(
            "editor.fold_mode",
            "Editor",
            "Folding",
            "Where fold regions come from: auto uses the syntax tree and falls back to indentation; indent uses indentation only; off disables folding.",
            SettingKind::Choice(&["auto", "indent", "off"]),
            true,
        ),
        s(
            "editor.scroll_off",
            "Editor",
            "Scroll Margin",
            "Lines kept visible above and below the cursor.",
            int(0, 100),
            true,
        ),
        s(
            "editor.scroll_lines",
            "Editor",
            "Wheel Scroll Lines",
            "Lines scrolled per mouse-wheel notch.",
            int(1, 100),
            true,
        ),
        s(
            "files.auto_save",
            "Files",
            "Auto Save",
            "Save each file by itself, half a second after the last key. It does not format, and never writes over a file that something else changed.",
            SettingKind::Bool,
            true,
        ),
        s(
            "files.hide_ignored",
            "Files",
            "Hide Files Ignored by Git",
            "Leave out of the explorer, Go to File and workspace search what .gitignore excludes. Off: they are shown too, dimmed in the explorer and after the others in results.",
            SettingKind::Bool,
            true,
        ),
        s(
            "format.on_save",
            "Formatting",
            "Format on Save",
            "Lay the file out again on each save, when there is a formatter for its language.",
            SettingKind::Bool,
            true,
        ),
        s(
            "format.run_project_code",
            "Formatting",
            "Allow Project Code",
            "Let Prettier use plugins and configurations written in JavaScript. They run code of the project, so turn this on only if you trust what you open. Projects cannot set it.",
            SettingKind::Bool,
            false,
        ),
        s(
            "layout.left_dock_width",
            "Layout",
            "Explorer Width",
            "Width of the file explorer, in columns, when clycody starts or this changes.",
            int(3, 500),
            true,
        ),
        s(
            "layout.bottom_dock_height",
            "Layout",
            "Bottom Panel Height",
            "Height of the problems / references panel, in rows.",
            int(3, 200),
            true,
        ),
        s(
            "layout.min_pane_width",
            "Layout",
            "Minimum Pane Width",
            "Splits and docks never squeeze an editor narrower than this.",
            int(5, 200),
            true,
        ),
        s(
            "layout.min_pane_height",
            "Layout",
            "Minimum Pane Height",
            "Splits and docks never squeeze an editor lower than this.",
            int(2, 100),
            true,
        ),
        s(
            "keymap.preset",
            "Keyboard",
            "Keymap Preset",
            "Base set of shortcuts. Your own shortcuts are applied on top of it.",
            SettingKind::Choice(&["cua"]),
            true,
        ),
    ];
    for l in LINTERS {
        out.push(s(
            &format!("lint.{}.enabled", l.name),
            "Linting",
            l.title,
            &format!("{} Only your user settings can change this.", l.about),
            SettingKind::Bool,
            false,
        ));
        if l.command.is_some() {
            out.push(s(
                &format!("lint.{}.command", l.name),
                "Linting",
                &format!("{}: Command", l.title),
                "Program to run, by name or path (the one in a project you trust, for example). Another program than the built-in one gets no arguments unless lint.*.args sets them.",
                SettingKind::Text,
                false,
            ));
        }
    }
    for server in SERVERS {
        let (k, name) = (server.key, server.title);
        let key = |field: &str| format!("lsp.{k}.{field}");
        out.push(s(
            &key("command"),
            "Languages",
            &format!("{name}: Server Command"),
            &format!("Program started as the language server. To install the built-in one: {}. Only your user settings can change this.", server.install),
            SettingKind::Text,
            false,
        ));
        out.push(s(&key("args"), "Languages", &format!("{name}: Server Arguments"), "Arguments for the server, separated by spaces. Empty keeps the built-in ones for the built-in command.", SettingKind::List, false));
        out.push(s(
            &key("debounce_ms"),
            "Languages",
            &format!("{name}: Change Delay"),
            "Milliseconds to wait after typing before the server sees the change.",
            int(0, 5000),
            true,
        ));
    }
    out
}

/// Description of `key`.
pub fn setting(key: &str) -> Option<SettingInfo> {
    settings().into_iter().find(|s| s.key == key)
}

impl Config {
    /// Effective value of setting `key`.
    pub fn get(&self, key: &str) -> Option<SettingValue> {
        use SettingValue::{Bool, Int, List, Text};
        let e = &self.editor;
        let l = &self.layout;
        Some(match key {
            "editor.tab_size" => Int(e.tab_size as i64),
            "editor.insert_spaces" => Bool(e.insert_spaces),
            "editor.auto_complete" => Bool(e.auto_complete),
            "editor.minimap" => Bool(e.minimap),
            "editor.detect_indent" => Bool(e.detect_indent),
            "editor.indent_guides" => Bool(e.indent_guides),
            "editor.bracket_colors" => Bool(e.bracket_colors),
            "editor.auto_close" => Bool(e.auto_close),
            "editor.fold_mode" => Text(
                match e.fold_mode {
                    FoldMode::Auto => "auto",
                    FoldMode::Indent => "indent",
                    FoldMode::Off => "off",
                }
                .into(),
            ),
            "editor.scroll_off" => Int(e.scroll_off as i64),
            "editor.scroll_lines" => Int(e.scroll_lines as i64),
            "files.hide_ignored" => Bool(self.files.hide_ignored),
            "files.auto_save" => Bool(self.files.auto_save),
            "format.on_save" => Bool(self.format.on_save),
            "format.run_project_code" => Bool(self.format.run_project_code),
            "layout.left_dock_width" => Int(l.left_dock_width.into()),
            "layout.bottom_dock_height" => Int(l.bottom_dock_height.into()),
            "layout.min_pane_width" => Int(l.limits.min_pane_width.into()),
            "layout.min_pane_height" => Int(l.limits.min_pane_height.into()),
            "keymap.preset" => Text("cua".into()),
            "appearance.theme" => Text(self.appearance.theme.clone()),
            "appearance.true_color" => Text(
                match self.appearance.true_color {
                    crate::TrueColor::Auto => "auto",
                    crate::TrueColor::On => "on",
                    crate::TrueColor::Off => "off",
                }
                .into(),
            ),
            "appearance.icons" => Text(
                match self.appearance.icons {
                    crate::IconSet::Auto => "auto",
                    crate::IconSet::Nerd => "nerd",
                    crate::IconSet::Unicode => "unicode",
                    crate::IconSet::Off => "off",
                }
                .into(),
            ),
            _ if key.starts_with("lint.") => {
                let (name, field) = key["lint.".len()..].split_once('.')?;
                match field {
                    "enabled" => Bool(self.lint_enabled(name)),
                    "command" => Text(self.linter(name)?.command),
                    _ => return None,
                }
            }
            _ => {
                let rest = key.strip_prefix("lsp.")?;
                let (lang, field) = rest.split_once('.')?;
                match field {
                    "command" => Text(self.server(lang)?.command),
                    "args" => List(self.server(lang)?.args),
                    "debounce_ms" => Int(self
                        .lsp_debounce(lang)
                        .map_or(DEFAULT_LSP_DEBOUNCE_MS, |d| d.as_millis() as i64)),
                    _ => return None,
                }
            }
        })
    }
}

/// A config file that settings can be written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// `~/.config/clycody/config.toml`.
    User,
    /// `<workspace>/.clycody/config.toml`.
    Project,
}

/// A `[[keymap.overrides]]` entry; `action: None` removes the binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyOverride {
    /// Scope.
    pub scope: Scope,
    /// Keys.
    pub chord: Chord,
    /// Action, or `None` for "unbound".
    pub action: Option<Action>,
}

fn walk<'a>(doc: &'a DocumentMut, key: &str) -> Option<&'a Item> {
    let mut item = doc.as_item();
    for part in key.split('.') {
        item = item.as_table_like()?.get(part)?;
    }
    Some(item)
}

impl ConfigSources {
    /// File of `layer` (`None`: no user file location is known).
    pub fn path(&self, layer: Layer) -> Option<&Path> {
        match layer {
            Layer::User => self.user.as_deref(),
            Layer::Project => Some(&self.project),
        }
    }

    fn document(&self, layer: Layer) -> Result<DocumentMut, String> {
        let Some(path) = self.path(layer) else {
            return Err("no user config location (set HOME or XDG_CONFIG_HOME)".into());
        };
        let text = read(path)?.unwrap_or_default();
        text.parse::<DocumentMut>()
            .map_err(|e| format!("{}: {}", path.display(), e.message()))
    }

    /// Value `layer`'s file sets for `key`, if it sets one.
    pub fn layer_value(&self, layer: Layer, key: &str) -> Option<SettingValue> {
        let info = setting(key)?;
        let doc = self.document(layer).ok()?;
        SettingValue::from_item(walk(&doc, key)?, &info.kind)
    }

    /// Value set for `key` by a `--set` flag.
    pub fn flag_value(&self, key: &str) -> Option<SettingValue> {
        let info = setting(key)?;
        let doc = self.flags.parse::<DocumentMut>().ok()?;
        SettingValue::from_item(walk(&doc, key)?, &info.kind)
    }

    /// Sets (or with `None`, removes) `key` in `layer`'s file, keeping its
    /// comments and layout. The result is validated before it is written.
    pub fn set(&self, layer: Layer, key: &str, new: Option<&SettingValue>) -> Result<(), String> {
        let info = setting(key).ok_or_else(|| format!("unknown setting {key}"))?;
        if layer == Layer::Project && !info.project_safe {
            return Err(format!(
                "{} can only be set in your user settings",
                info.title
            ));
        }
        let mut doc = self.document(layer)?;
        let lead = take_lead(&mut doc);
        let parts: Vec<&str> = key.split('.').collect();
        let (name, tables) = parts.split_last().expect("keys have a dot");
        match new {
            Some(v) => {
                let mut table = doc.as_table_mut();
                for t in tables {
                    let entry = table.entry(t).or_insert_with(|| {
                        let mut new = Table::new();
                        new.set_implicit(true);
                        Item::Table(new)
                    });
                    table = entry
                        .as_table_mut()
                        .ok_or_else(|| format!("{t} is not a table in the config file"))?;
                }
                match table.get_mut(name).and_then(Item::as_value_mut) {
                    // Keep the comments around the old value.
                    Some(old) => {
                        let decor = old.decor().clone();
                        if let Item::Value(mut new) = v.to_item() {
                            *new.decor_mut() = decor;
                            *old = new;
                        }
                    }
                    None => {
                        table.insert(name, v.to_item());
                    }
                }
            }
            None => {
                remove(doc.as_table_mut(), &parts);
            }
        }
        self.write(layer, &doc, &lead)
    }

    /// `[[keymap.overrides]]` of the user file.
    pub fn user_overrides(&self) -> Vec<KeyOverride> {
        let Ok(doc) = self.document(Layer::User) else {
            return Vec::new();
        };
        let Some(list) = walk(&doc, "keymap.overrides").and_then(Item::as_array_of_tables) else {
            return Vec::new();
        };
        list.iter().filter_map(read_override).collect()
    }

    /// Binds `chord` in `scope` to `action` (`None` unbinds it) in the user
    /// file, replacing an override for the same keys.
    pub fn set_binding(
        &self,
        scope: Scope,
        chord: Chord,
        action: Option<Action>,
    ) -> Result<(), String> {
        self.edit_overrides(|list| {
            list.retain(|t| read_override(t).is_none_or(|o| o.scope != scope || o.chord != chord));
            let mut t = Table::new();
            t.insert("scope", value(scope.id()));
            t.insert("chord", value(chord.to_string().to_lowercase()));
            t.insert("action", value(action.map_or("none", Action::id)));
            list.push(t);
        })
    }

    /// Removes the user overrides `drop` matches.
    pub fn remove_overrides(&self, drop: impl Fn(&KeyOverride) -> bool) -> Result<(), String> {
        self.edit_overrides(|list| list.retain(|t| read_override(t).is_none_or(|o| !drop(&o))))
    }

    fn edit_overrides(&self, edit: impl FnOnce(&mut ArrayOfTables)) -> Result<(), String> {
        let mut doc = self.document(Layer::User)?;
        let lead = take_lead(&mut doc);
        let keymap = doc
            .as_table_mut()
            .entry("keymap")
            .or_insert_with(|| {
                let mut t = Table::new();
                t.set_implicit(true);
                Item::Table(t)
            })
            .as_table_mut()
            .ok_or("keymap is not a table in the config file")?;
        let list = keymap
            .entry("overrides")
            .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or("keymap.overrides is not a list of tables")?;
        edit(list);
        if list.is_empty() {
            keymap.remove("overrides");
        }
        if keymap.is_empty() {
            doc.as_table_mut().remove("keymap");
        }
        self.write(Layer::User, &doc, &lead)
    }

    fn write(&self, layer: Layer, doc: &DocumentMut, lead: &str) -> Result<(), String> {
        let path: PathBuf = self.path(layer).ok_or("no config location")?.to_path_buf();
        let body = doc.to_string();
        let text = match (lead.is_empty(), body.is_empty()) {
            (true, _) => body,
            (false, true) => lead.to_string(),
            (false, false) => format!("{}\n\n{body}", lead.trim_end()),
        };
        parse(&text).map_err(|(at, message)| format!("would be invalid{at}: {message}"))?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        // Write then rename, so a crash never leaves half a file.
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A file holding only comments keeps them as trailing text, which an edit
/// would push below the new settings: take them out to write them first.
fn take_lead(doc: &mut DocumentMut) -> String {
    if !doc.as_table().is_empty() {
        return String::new();
    }
    let lead = doc.trailing().as_str().unwrap_or_default().to_string();
    doc.set_trailing("");
    lead
}

/// Removes `parts` from `table`, then any table the removal emptied.
fn remove(table: &mut Table, parts: &[&str]) -> bool {
    match parts {
        [] => false,
        [last] => table.remove(last).is_some(),
        [first, rest @ ..] => {
            let Some(inner) = table.get_mut(first).and_then(Item::as_table_mut) else {
                return false;
            };
            let removed = remove(inner, rest);
            if inner.is_empty() {
                table.remove(first);
            }
            removed
        }
    }
}

fn read_override(t: &Table) -> Option<KeyOverride> {
    let scope = Scope::from_id(t.get("scope")?.as_str()?)?;
    let chord = Chord::parse(t.get("chord")?.as_str()?).ok()?;
    let action = match t.get("action")?.as_str()? {
        "none" => None,
        id => Some(Action::from_id(id)?),
    };
    Some(KeyOverride {
        scope,
        chord,
        action,
    })
}
