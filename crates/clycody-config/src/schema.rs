//! The TOML file format: one [`PartialConfig`] per layer.

use std::collections::BTreeMap;
use std::time::Duration;

use clycody_layout::{Action, Chord, Keymap, LayoutConfig, Scope};
use clycody_lsp::{LINTERS, SERVERS, linter_info, server_info};
use serde::de::{Deserialize, Deserializer, Error};

use crate::{Config, EditorSettings, LayoutSettings, LintSettings, LspSettings};

/// One layer. Absent fields fall through to the layer below.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct PartialConfig {
    /// Format version; only checked.
    #[serde(rename = "version")]
    _version: Option<Bounded<1, 1>>,
    editor: PartialEditor,
    layout: PartialLayout,
    appearance: PartialAppearance,
    files: PartialFiles,
    format: PartialFormat,
    keymap: PartialKeymap,
    lsp: BTreeMap<Language, PartialLsp>,
    lint: BTreeMap<LinterName, PartialLint>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialEditor {
    tab_size: Option<Bounded<1, 16>>,
    insert_spaces: Option<bool>,
    scroll_off: Option<Bounded<0, 100>>,
    scroll_lines: Option<Bounded<1, 100>>,
    auto_complete: Option<bool>,
    minimap: Option<bool>,
    detect_indent: Option<bool>,
    indent_guides: Option<bool>,
    bracket_colors: Option<bool>,
    auto_close: Option<bool>,
    fold_mode: Option<crate::FoldMode>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialLayout {
    left_dock_width: Option<Bounded<3, 500>>,
    bottom_dock_height: Option<Bounded<3, 200>>,
    min_pane_width: Option<Bounded<5, 200>>,
    min_pane_height: Option<Bounded<2, 100>>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialAppearance {
    theme: Option<ThemeName>,
    true_color: Option<crate::TrueColor>,
    icons: Option<crate::IconSet>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialFormat {
    on_save: Option<bool>,
    run_project_code: Option<bool>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialFiles {
    hide_ignored: Option<bool>,
    auto_save: Option<bool>,
}

/// A theme id: letters, digits, `-` and `_` (file names of the themes folder).
#[derive(Debug, Clone)]
struct ThemeName(String);

impl<'de> Deserialize<'de> for ThemeName {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let ok = !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok {
            Ok(Self(s.to_lowercase()))
        } else {
            Err(D::Error::custom(format!(
                "`{s}` is not a theme name (letters, digits, - and _)"
            )))
        }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialKeymap {
    preset: Option<Preset>,
    overrides: Vec<Override>,
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Preset {
    Cua,
}

impl Preset {
    fn keymap(self) -> Keymap {
        match self {
            Self::Cua => Keymap::cua(),
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Override {
    scope: Parsed<Scope>,
    chord: Parsed<Chord>,
    /// `"none"` removes the binding.
    action: Parsed<Bound>,
}

/// Action of an override, or none (unbinds the keys).
#[derive(Debug, Clone, Copy)]
struct Bound(Option<Action>);

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialLsp {
    command: Option<Command>,
    args: Option<Vec<String>>,
    debounce_ms: Option<Bounded<0, 5000>>,
}

/// `enabled = true` alone is enough for a built-in linter; another one needs
/// a command and its languages.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct PartialLint {
    enabled: Option<bool>,
    command: Option<Command>,
    args: Option<Vec<String>>,
    languages: Option<Vec<String>>,
}

impl PartialConfig {
    /// Removes what an untrusted repository must not decide: programs to run
    /// and key bindings. Returns the names of the settings dropped.
    pub(crate) fn strip_untrusted(&mut self) -> Vec<String> {
        let mut dropped = Vec::new();
        if !std::mem::take(&mut self.keymap.overrides).is_empty() {
            dropped.push("keymap.overrides".to_string());
        }
        for (language, lsp) in &mut self.lsp {
            let command = lsp.command.take().is_some();
            let args = lsp.args.take().is_some();
            if command || args {
                dropped.push(format!("lsp.{}", language.0));
            }
        }
        if self.format.run_project_code.take().is_some() {
            dropped.push("format.run_project_code".to_string());
        }
        let lint = std::mem::take(&mut self.lint);
        dropped.extend(lint.into_keys().map(|name| format!("lint.{}", name.0)));
        dropped
    }

    /// A mistake that involves more than one field.
    pub(crate) fn mistake(&self) -> Option<String> {
        let known = |n: &LinterName| linter_info(&n.0).is_some();
        let own = self.lint.iter().filter(|(n, _)| !known(n));
        let (name, _) = own
            .into_iter()
            .find(|(_, l)| l.command.is_none() || l.languages.is_none())?;
        let known: Vec<&str> = LINTERS.iter().map(|l| l.name).collect();
        Some(format!(
            "lint.{}: not a built-in linter ({}), so it needs command and languages",
            name.0,
            known.join(", ")
        ))
    }

    /// Merges `layers`, lowest precedence first, over the defaults.
    pub(crate) fn merge(layers: Vec<Self>) -> Config {
        let mut config = Config::default();
        // The preset is chosen before any override, so a layer naming one
        // keeps the overrides of the layers below.
        set(
            &mut config.keymap,
            layers
                .iter()
                .rev()
                .find_map(|l| l.keymap.preset)
                .map(Preset::keymap),
        );
        for layer in layers {
            layer.apply(&mut config);
        }
        config
    }

    fn apply(self, config: &mut Config) {
        self.editor.apply(&mut config.editor);
        self.layout.apply(&mut config.layout);
        set(
            &mut config.appearance.theme,
            self.appearance.theme.map(|t| t.0),
        );
        set(
            &mut config.appearance.true_color,
            self.appearance.true_color,
        );
        set(&mut config.appearance.icons, self.appearance.icons);
        set(&mut config.files.hide_ignored, self.files.hide_ignored);
        set(&mut config.files.auto_save, self.files.auto_save);
        let format = self.format;
        set(&mut config.format.on_save, format.on_save);
        set(&mut config.format.run_project_code, format.run_project_code);
        for o in self.keymap.overrides {
            match o.action.0.0 {
                Some(action) => config.keymap.bind(o.scope.0, o.chord.0, action),
                None => config.keymap.unbind(o.scope.0, o.chord.0),
            }
        }
        for (language, lsp) in self.lsp {
            lsp.apply(config.lsp.entry(language.0).or_default());
        }
        for (name, lint) in self.lint {
            lint.apply(config.lint.entry(name.0).or_default());
        }
    }
}

/// Overwrites `slot` when the layer sets a value.
fn set<T>(slot: &mut T, value: Option<impl Into<T>>) {
    if let Some(v) = value {
        *slot = v.into();
    }
}

impl PartialEditor {
    fn apply(self, out: &mut EditorSettings) {
        set(&mut out.tab_size, self.tab_size);
        set(&mut out.insert_spaces, self.insert_spaces);
        set(&mut out.scroll_off, self.scroll_off);
        set(&mut out.scroll_lines, self.scroll_lines);
        set(&mut out.auto_complete, self.auto_complete);
        set(&mut out.minimap, self.minimap);
        set(&mut out.detect_indent, self.detect_indent);
        set(&mut out.indent_guides, self.indent_guides);
        set(&mut out.bracket_colors, self.bracket_colors);
        set(&mut out.auto_close, self.auto_close);
        set(&mut out.fold_mode, self.fold_mode);
    }
}

impl PartialLayout {
    fn apply(self, out: &mut LayoutSettings) {
        set(&mut out.left_dock_width, self.left_dock_width);
        set(&mut out.bottom_dock_height, self.bottom_dock_height);
        let LayoutConfig {
            min_pane_width,
            min_pane_height,
        } = &mut out.limits;
        set(min_pane_width, self.min_pane_width);
        set(min_pane_height, self.min_pane_height);
    }
}

impl PartialLsp {
    fn apply(self, out: &mut LspSettings) {
        out.command = self.command.map(|c| c.0).or(out.command.take());
        out.args = self.args.or(out.args.take());
        out.debounce = self
            .debounce_ms
            .map(|ms| Duration::from_millis(ms.0.into()))
            .or(out.debounce);
    }
}

impl PartialLint {
    fn apply(self, out: &mut LintSettings) {
        out.enabled = self.enabled.or(out.enabled);
        out.command = self.command.map(|c| c.0).or(out.command.take());
        out.args = self.args.or(out.args.take());
        out.languages = self.languages.or(out.languages.take());
    }
}

/// An integer within `LO..=HI`.
#[derive(Debug, Clone, Copy)]
struct Bounded<const LO: u16, const HI: u16>(u16);

impl<'de, const LO: u16, const HI: u16> Deserialize<'de> for Bounded<LO, HI> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let n = i64::deserialize(d)?;
        u16::try_from(n)
            .ok()
            .filter(|n| (LO..=HI).contains(n))
            .map(Self)
            .ok_or_else(|| D::Error::custom(format!("{n} is out of range ({LO} to {HI})")))
    }
}

impl<const LO: u16, const HI: u16> From<Bounded<LO, HI>> for u16 {
    fn from(b: Bounded<LO, HI>) -> Self {
        b.0
    }
}

impl<const LO: u16, const HI: u16> From<Bounded<LO, HI>> for usize {
    fn from(b: Bounded<LO, HI>) -> Self {
        b.0.into()
    }
}

/// A value written as a string and parsed by its own type.
#[derive(Debug)]
struct Parsed<T>(T);

trait FromText: Sized {
    fn from_text(s: &str) -> Result<Self, String>;
}

impl<'de, T: FromText> Deserialize<'de> for Parsed<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        T::from_text(&s).map(Self).map_err(D::Error::custom)
    }
}

impl FromText for Chord {
    fn from_text(s: &str) -> Result<Self, String> {
        Chord::parse(s)
    }
}

impl FromText for Bound {
    fn from_text(s: &str) -> Result<Self, String> {
        if s == "none" {
            return Ok(Self(None));
        }
        Action::from_id(s)
            .map(|a| Self(Some(a)))
            .ok_or_else(|| format!("unknown action `{s}` (or \"none\" to unbind)"))
    }
}

impl FromText for Scope {
    fn from_text(s: &str) -> Result<Self, String> {
        Scope::from_id(s).ok_or_else(|| {
            let known: Vec<&str> = Scope::ALL.iter().map(|s| s.id()).collect();
            format!("unknown scope `{s}` (expected {})", known.join(", "))
        })
    }
}

/// Non-empty executable name or path.
#[derive(Debug)]
struct Command(String);

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.trim().is_empty() {
            return Err(D::Error::custom("command is empty"));
        }
        Ok(Self(s))
    }
}

/// Key of an `[lsp.<language>]` table.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Language(String);

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if !SERVERS.iter().any(|known| known.key == s) {
            let known: Vec<&str> = SERVERS.iter().map(|s| s.key).collect();
            let known = known.join(", ");
            return Err(D::Error::custom(format!(
                "unknown language `{s}` (expected {known})"
            )));
        }
        Ok(Self(s))
    }
}

/// Name of a `[lint.<name>]` table.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LinterName(String);

impl<'de> Deserialize<'de> for LinterName {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        // Servers and linters share their names.
        if server_info(&s).is_some() {
            return Err(D::Error::custom(format!(
                "`{s}` is a language, not a linter"
            )));
        }
        Ok(Self(s))
    }
}
