//! Layer locations, loading and change detection.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Config;
use crate::schema::PartialConfig;

/// Larger files are refused: project files come from untrusted repositories.
const MAX_FILE_BYTES: u64 = 1 << 20;

/// Outcome of loading every layer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loaded {
    /// Merged settings, without the layers in `errors`.
    pub config: Config,
    /// One `layer:line:column: message` per broken layer.
    pub errors: Vec<String>,
    /// Settings ignored on purpose.
    pub notices: Vec<String>,
}

/// Where the layers come from, lowest precedence first: user file, project
/// file, `--set` flags.
#[derive(Debug, Clone)]
pub struct ConfigSources {
    pub(crate) user: Option<PathBuf>,
    pub(crate) project: PathBuf,
    /// `--set` assignments as TOML, already validated.
    pub(crate) flags: String,
}

impl ConfigSources {
    /// Sources for the workspace at `root`. Fails on invalid `--set` flags.
    pub fn new(user: Option<PathBuf>, root: &Path, set: &[String]) -> Result<Self, String> {
        let flags = set.join("\n");
        parse(&flags).map_err(|(_, message)| format!("--set: {message}"))?;
        Ok(Self {
            user,
            project: root.join(".clycody").join("config.toml"),
            flags,
        })
    }

    /// Like [`new`](Self::new) with `--config <file>` replacing the user file,
    /// which must exist.
    pub fn with_file(file: &Path, root: &Path, set: &[String]) -> Result<Self, String> {
        read(file)
            .and_then(|text| text.ok_or_else(|| "no such file".into()))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        Self::new(Some(file.to_path_buf()), root, set)
    }

    /// Reads and merges every layer.
    pub fn load(&self) -> Loaded {
        let mut errors = Vec::new();
        let mut notices = Vec::new();
        let user = self
            .user
            .as_deref()
            .and_then(|p| layer("User config", p, &mut errors));
        let mut project = layer("Project config", &self.project, &mut errors);
        let dropped = project
            .as_mut()
            .map(PartialConfig::strip_untrusted)
            .unwrap_or_default();
        if !dropped.is_empty() {
            notices.push(format!(
                "Project config: ignored {} (only allowed in your user config)",
                dropped.join(", ")
            ));
        }
        let flags = parse(&self.flags).ok();
        Loaded {
            config: PartialConfig::merge([user, project, flags].into_iter().flatten().collect()),
            errors,
            notices,
        }
    }

    fn stamps(&self) -> Stamps {
        let stamp = |p: &Path| {
            let m = fs::metadata(p).ok()?;
            Some((m.modified().ok()?, m.len()))
        };
        [self.user.as_deref().and_then(stamp), stamp(&self.project)]
    }
}

/// Modification time and size of the user and project files.
type Stamps = [Option<(SystemTime, u64)>; 2];

/// Detects changes to the config files by polling, which also covers files
/// that do not exist yet, atomic renames and network mounts.
#[derive(Debug)]
pub struct Watcher {
    sources: ConfigSources,
    loaded: Stamps,
    last: Stamps,
}

impl Watcher {
    /// Create it before the first load, so no change in between is missed.
    pub fn new(sources: ConfigSources) -> Self {
        let now = sources.stamps();
        Self {
            sources,
            loaded: now,
            last: now,
        }
    }

    /// Watched sources.
    pub fn sources(&self) -> &ConfigSources {
        &self.sources
    }

    /// Reloads once a change has stayed the same for two polls, so the poll
    /// interval is also the debounce.
    pub fn poll(&mut self) -> Option<Loaded> {
        let now = self.sources.stamps();
        let settled = now == self.last;
        self.last = now;
        if !settled || now == self.loaded {
            return None;
        }
        self.loaded = now;
        Some(self.sources.load())
    }
}

/// Default user config file. `env` looks up environment variables.
pub fn user_config_path(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let dir = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) {
        dir("APPDATA")
    } else {
        dir("XDG_CONFIG_HOME").or_else(|| Some(dir("HOME")?.join(".config")))
    };
    Some(base?.join("clycody").join("config.toml"))
}

/// Parses the layer at `path`; problems go to `errors`, prefixed with the
/// short `label` because full paths do not fit the status bar.
fn layer(label: &str, path: &Path, errors: &mut Vec<String>) -> Option<PartialConfig> {
    let parsed = match read(path) {
        Ok(text) => parse(&text?),
        Err(message) => Err((String::new(), message)),
    };
    parsed
        .map_err(|(at, message)| errors.push(format!("{label}{at}: {message}")))
        .ok()
}

/// Text of `path`, or `None` if it does not exist.
pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(e) => return Err(e.to_string()),
    };
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err("file is too large for a config".into());
    }
    fs::read_to_string(path)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Parses one layer. Errors are `(":line:column", one-line message)`.
pub(crate) fn parse(text: &str) -> Result<PartialConfig, (String, String)> {
    let layer: PartialConfig = toml::from_str(text).map_err(|e: toml::de::Error| {
        let at = e.span().map_or_else(String::new, |s| {
            let before = text.get(..s.start).unwrap_or(text);
            let line = before.matches('\n').count() + 1;
            let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
            format!(":{line}:{column}")
        });
        let message = e.message().lines().collect::<Vec<_>>().join(", ");
        (at, message)
    })?;
    match layer.mistake() {
        Some(message) => Err((String::new(), message)),
        None => Ok(layer),
    }
}
