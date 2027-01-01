//! clycody-config: layered TOML settings.
//!
//! - `schema`: the file format. Every field is optional and validated while
//!   parsing, so each error points at its line and column.
//! - [`ConfigSources`]: where the layers live. Loading merges them over the
//!   built-in defaults into a [`Config`]; a broken layer is skipped and reported.
//! - [`Watcher`]: change detection for hot reload. It owns no thread: the UI
//!   loop polls it from a background one.
//!
//! See `docs/config.md`.

mod registry;
mod schema;
mod sources;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use clycody_layout::{Keymap, LayoutConfig, Workspace};
use clycody_lsp::{
    LINTERS, SERVERS, ServerConfig, add_builtin_linter, default_linter, default_server,
    linter_info, server_key,
};

pub use registry::{
    DEFAULT_LSP_DEBOUNCE_MS, KeyOverride, Layer, SettingInfo, SettingKind, SettingValue, setting,
    settings,
};
pub use sources::{ConfigSources, Loaded, Watcher, user_config_path};

/// `[editor]` settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorSettings {
    /// Display width of a tab and size of one indent step.
    pub tab_size: usize,
    /// Tab inserts spaces instead of a tab character.
    pub insert_spaces: bool,
    /// Lines kept visible above/below the cursor.
    pub scroll_off: usize,
    /// Lines scrolled per wheel notch.
    pub scroll_lines: usize,
    /// Open completion while typing (else only with `Ctrl+Space`).
    pub auto_complete: bool,
    /// Miniature of the file beside the text.
    pub minimap: bool,
    /// Where fold regions come from.
    pub fold_mode: FoldMode,
    /// Indent like the file already does, or as its language usually does.
    pub detect_indent: bool,
    /// Lines that show the indentation.
    pub indent_guides: bool,
    /// Brackets coloured by depth.
    pub bracket_colors: bool,
    /// Close brackets, quotes and tags while typing.
    pub auto_close: bool,
}

/// Source of fold regions (`editor.fold_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FoldMode {
    /// Syntax tree when the language has a grammar, else indentation.
    #[default]
    Auto,
    /// Indentation only.
    Indent,
    /// No folding.
    Off,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            tab_size: 4,
            insert_spaces: true,
            scroll_off: 3,
            scroll_lines: 3,
            auto_complete: true,
            minimap: true,
            fold_mode: FoldMode::Auto,
            detect_indent: true,
            indent_guides: true,
            bracket_colors: true,
            auto_close: true,
        }
    }
}

/// `[files]` settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilesSettings {
    /// Leave what Git ignores out of the explorer, Go to File and search.
    pub hide_ignored: bool,
    /// Save files by themselves, shortly after the last key.
    pub auto_save: bool,
}

/// `[format]` settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatSettings {
    /// Format documents when they are saved.
    pub on_save: bool,
    /// Let formatters run code of the project (Prettier plugins and
    /// configurations written in JavaScript).
    pub run_project_code: bool,
}

/// `[appearance]` settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceSettings {
    /// Colour theme id (a built-in name or a file in the themes folder).
    pub theme: String,
    /// Whether to send true colour (24-bit) to the terminal.
    pub true_color: TrueColor,
    /// Glyphs used for file icons.
    pub icons: IconSet,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            true_color: TrueColor::Auto,
            icons: IconSet::Auto,
        }
    }
}

/// `appearance.true_color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrueColor {
    /// Guess from the environment (`COLORTERM`, `TERM`, `TERM_PROGRAM`).
    #[default]
    Auto,
    /// Always 24-bit colour.
    On,
    /// Nearest 256-colour.
    Off,
}

/// `appearance.icons`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IconSet {
    /// Nerd Font glyphs in terminals known to include them, else Unicode.
    #[default]
    Auto,
    /// Nerd Font glyphs.
    Nerd,
    /// Symbols most fonts have.
    Unicode,
    /// No icons.
    Off,
}

/// `[layout]` settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutSettings {
    /// Explorer width in columns.
    pub left_dock_width: u16,
    /// Bottom panel height in rows.
    pub bottom_dock_height: u16,
    /// Pane size limits.
    pub limits: LayoutConfig,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        let ws = Workspace::new();
        Self {
            left_dock_width: ws.left.size,
            bottom_dock_height: ws.bottom.size,
            limits: LayoutConfig::default(),
        }
    }
}

/// `[lsp.<language>]` settings; `None` keeps the built-in value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct LspSettings {
    command: Option<String>,
    args: Option<Vec<String>>,
    debounce: Option<Duration>,
}

/// `[lint.<name>]` settings; `None` keeps the built-in value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct LintSettings {
    enabled: Option<bool>,
    command: Option<String>,
    args: Option<Vec<String>>,
    /// Language ids, or `*` for all.
    languages: Option<Vec<String>>,
}

/// Effective settings: every layer merged and validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Editor.
    pub editor: EditorSettings,
    /// Docks and panes.
    pub layout: LayoutSettings,
    /// Colours.
    pub appearance: AppearanceSettings,
    /// Which files are shown.
    pub files: FilesSettings,
    /// Formatting documents.
    pub format: FormatSettings,
    /// Preset plus overrides.
    pub keymap: Keymap,
    lsp: BTreeMap<String, LspSettings>,
    lint: BTreeMap<String, LintSettings>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            editor: EditorSettings::default(),
            layout: LayoutSettings::default(),
            appearance: AppearanceSettings::default(),
            files: FilesSettings::default(),
            format: FormatSettings::default(),
            keymap: Keymap::cua(),
            lsp: BTreeMap::new(),
            lint: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Server for an LSP language id: the configured one over the built-in table.
    pub fn server(&self, language_id: &str) -> Option<ServerConfig> {
        let mut server = default_server(language_id)?;
        let Some(custom) = self.lsp.get(server_key(language_id)) else {
            return Some(server);
        };
        if let Some(command) = custom.command.as_ref().filter(|c| **c != server.command) {
            // The built-in arguments only make sense for the built-in command.
            server.command = command.clone();
            server.args.clear();
        }
        if let Some(args) = &custom.args {
            server.args = args.clone();
        }
        // What the user chose is what runs.
        if custom.command.is_some() || custom.args.is_some() {
            server.fallbacks.clear();
            server.expected = true;
        }
        Some(server)
    }

    /// Whether the linter `name` may run.
    pub fn lint_enabled(&self, name: &str) -> bool {
        let chosen = self.lint.get(name).and_then(|l| l.enabled);
        chosen.unwrap_or_else(|| linter_info(name).is_none_or(|l| l.enabled))
    }

    /// Linter `name` as configured; `None` if it is not a program.
    fn linter(&self, name: &str) -> Option<ServerConfig> {
        let builtin = default_linter(name);
        let Some(custom) = self.lint.get(name) else {
            return builtin;
        };
        let mut server = match (&custom.command, builtin) {
            // The same program somewhere else.
            (Some(command), Some(builtin))
                if Path::new(command).file_stem() == Some(builtin.command.as_ref()) =>
            {
                ServerConfig {
                    command: command.clone(),
                    ..builtin
                }
            }
            // The project files it looks for stay the same.
            (Some(command), builtin) => ServerConfig {
                markers: builtin.map(|b| b.markers).unwrap_or_default(),
                ..ServerConfig::linter(name, command)
            },
            (None, builtin) => builtin?,
        };
        if let Some(args) = &custom.args {
            server.args = args.clone();
        }
        // Asked for by name: say so if it is missing.
        server.expected = custom.enabled == Some(true) || custom.command.is_some();
        Some(server)
    }

    fn lints(&self, name: &str, language_id: &str) -> bool {
        let custom = self.lint.get(name).and_then(|l| l.languages.as_ref());
        match (custom, linter_info(name)) {
            (Some(ids), _) => ids
                .iter()
                .any(|id| id == "*" || id == language_id || id == server_key(language_id)),
            (None, Some(info)) => info.languages.contains(&language_id),
            (None, None) => false,
        }
    }

    /// Everything to run for an LSP language id: its server, then linters.
    pub fn servers(&self, language_id: &str) -> Vec<ServerConfig> {
        let mut main = self.server(language_id);
        let mut names: Vec<&str> = LINTERS.iter().map(|l| l.name).collect();
        names.extend(self.lint.keys().map(String::as_str));
        names.retain(|n| self.lints(n, language_id) && self.lint_enabled(n));
        let mut linters: Vec<ServerConfig> = Vec::new();
        for name in names {
            if linters.iter().any(|l| l.id == name) {
                continue;
            }
            match (self.linter(name), &mut main) {
                (Some(server), _) => linters.push(server),
                (None, Some(main)) => add_builtin_linter(main, name),
                (None, None) => {}
            }
        }
        main.into_iter().chain(linters).collect()
    }

    /// Configured delay between an edit and `didChange`.
    pub fn lsp_debounce(&self, language_id: &str) -> Option<Duration> {
        self.lsp.get(server_key(language_id))?.debounce
    }

    /// Would `other` start any language server or linter differently?
    pub fn servers_differ(&self, other: &Config) -> bool {
        let commands =
            |c: &Config| -> Vec<_> { SERVERS.iter().filter_map(|s| c.server(s.key)).collect() };
        self.lint != other.lint || commands(self) != commands(other)
    }
}
