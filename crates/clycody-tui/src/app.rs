//! Application state and input handling. No terminal access: tests drive
//! [`App::handle`] and render into a ratatui `TestBackend`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clycody_config::{Config, ConfigSources, Layer, Loaded};
use clycody_core::fold::FoldState;
use clycody_core::ops::Change;
use clycody_core::{CharRange, DocId, DocVersion, DocumentBuffer, Edit, EditSource, Selection};
use clycody_layout::frame::{self, LayoutConfig, TabInfo};
use clycody_layout::palette::{self, Mode, Palette};
use clycody_layout::tree::{Divider, ratio_at};
use clycody_layout::{
    Action, Axis, Direction, DockSide, FrameLayout, HitTarget, Key, Keymap, PaneId, Rect, Scope,
    TabContent, TabId, Workspace,
};

use clycody_lsp::{LspCommand, LspEvent, PositionEncoding, Reply, RequestKind, Severity};
use clycody_syntax::{Lang, Syntax};

use crate::appearance::AppliedTheme;
use crate::arrange::{Border, HIGHLIGHT_TTL, TabDrag};
use crate::bars::{BarDrag, Bars};
use crate::clipboard;
use crate::completion::Completion;
use crate::db_ui::{Area, DbRequest, DbState};
use crate::docker_ui::{DockerRequest, DockerState};
use crate::editor::{self, EditorConfig, EditorKey, View};
use crate::explorer::Explorer;
use crate::find::Find;
use crate::folding::{LineShift, ViewFolds};
use crate::format::{FormatJob, Formatting};
use crate::git_ui::GitState;
use crate::input::{Button, InputEvent, KeyInput, MouseInput, MouseKind};
use crate::magic::MagicMode;
use crate::nav::{self, Hover, Nav, Panel, PanelState, Places};
use crate::preview::Preview;
use crate::prompt::Prompt;
use crate::search::SearchRequest;
use crate::search_ui::SearchState;
use crate::sessions::{TermRequest, Terminals};
use crate::settings_ui::SettingsState;
use crate::structure::Structure;
use crate::theme;
use crate::tunnels::TunnelState;
use crate::walk::FileIndex;

/// Which area receives keys (overlays aside).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The focused pane's editor.
    Editor,
    /// The file explorer dock.
    Explorer,
    /// The bottom panel.
    Panel,
}

/// What a palette row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    /// Open a workspace-relative file.
    OpenFile(String),
    /// Run an action.
    Run(Action),
    /// Jump to 0-based `(line, col)`.
    GotoLine(usize, usize),
    /// Show an open tab.
    GoToTab(PaneId, TabId),
    /// Change the setting with this key, or open it in the settings.
    Setting(String),
    /// Use the theme with this id.
    Theme(String),
    /// Title of a section (never selected).
    Heading,
    /// Informational row.
    None,
}

/// A palette row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    /// Main text.
    pub label: String,
    /// Right-aligned hint (keybinding).
    pub detail: String,
    /// Fuzzy-matched char positions in `label`.
    pub positions: Vec<usize>,
    /// Effect.
    pub action: PaletteAction,
}

/// Open palette.
#[derive(Debug, Clone)]
pub struct PaletteState {
    /// Input model.
    pub palette: Palette,
    /// Rows for the current query.
    pub items: Vec<PaletteItem>,
    /// Focus to restore on close.
    pub return_focus: Focus,
    /// Box drawn this frame.
    pub rect: Rect,
    /// Rows of items visible this frame.
    pub visible: usize,
    /// Quick actions of the command center, placed this frame.
    pub bar: Rect,
    /// The quick action chosen, when the keys are there.
    pub quick: Option<usize>,
}

/// A file index for the worker thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexRequest {
    /// Repeated in the answers.
    pub id: u64,
    /// Leave out what Git ignores.
    pub hide_ignored: bool,
    /// There is a list already, maybe out of date.
    pub again: bool,
}

/// Opening the palette looks for files again, but not sooner than this.
const INDEX_AGAIN: Duration = Duration::from_secs(2);

/// Transient status-bar message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Text.
    pub text: String,
    /// Warning style.
    pub warn: bool,
    /// When it was posted.
    pub at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Armed {
    Quit,
    Close(TabId),
    Reload(TabId),
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Divider(Divider),
    Dock(DockSide),
    Select { pane: PaneId, tab: TabId },
    PreviewSelect { pane: PaneId, tab: TabId },
    TermSelect(PaneId),
    Bar(BarDrag),
}

/// Syntax state of one document.
#[derive(Debug)]
pub struct DocSyntax {
    /// Parser and tree.
    pub syntax: Syntax,
    /// Document version the tree matches.
    pub parsed: Option<DocVersion>,
}

/// A diagnostic resolved to document positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    /// Chars covered (may be empty).
    pub range: CharRange,
    /// Severity.
    pub severity: Severity,
    /// Message.
    pub message: String,
    /// Producer (`rustc`, `clippy`…).
    pub source: Option<String>,
    /// Rule or error code (`F401`, `E0308`…).
    pub code: Option<String>,
    /// Server group or linter that reported it.
    pub server: String,
    /// 0-based line of the start.
    pub line: usize,
    /// 0-based char column of the start.
    pub col: usize,
}

/// A request for the I/O side (drained by the UI loop).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoRequest {
    /// LSP language id.
    pub language_id: String,
    /// Command.
    pub cmd: LspCommand,
}

/// Default delay between the last edit and `didChange`.
pub const LSP_DEBOUNCE: Duration = Duration::from_millis(120);

const STATUS_TTL: Duration = Duration::from_secs(5);
const MULTI_CLICK: Duration = Duration::from_millis(400);
const PALETTE_ROWS: usize = 12;
/// Score a file in an ignored folder loses in Go to File: about one matched letter.
const BULK_PENALTY: i32 = 16;

/// The editor application.
pub struct App {
    /// Workspace root.
    pub root: PathBuf,
    /// Panes, tabs and docks.
    pub ws: Workspace,
    /// Open documents.
    pub docs: BTreeMap<DocId, DocumentBuffer>,
    /// View state per tab.
    pub views: HashMap<TabId, View>,
    /// Syntax trees per document (languages with a grammar only).
    pub syntax: HashMap<DocId, DocSyntax>,
    /// Brackets and indentation of the documents on screen.
    pub structure: HashMap<DocId, Structure>,
    /// Key bindings.
    pub keymap: Keymap,
    /// Editor settings.
    pub cfg: EditorConfig,
    /// Layout limits.
    pub layout_cfg: LayoutConfig,
    /// Settings in effect; `keymap`, `cfg` and `layout_cfg` derive from them.
    settings: Config,
    /// Settings the language servers were started from.
    server_settings: Config,
    /// Keyboard focus.
    pub focus: Focus,
    /// Open command palette.
    pub palette: Option<PaletteState>,
    /// File explorer.
    pub explorer: Explorer,
    /// Workspace file index (relative paths).
    pub files: Vec<String>,
    /// Files in folders Git ignores, when shown (relative paths).
    pub bulk_files: Vec<String>,
    /// Index for the UI loop to start.
    pub index_out: Option<IndexRequest>,
    index_id: u64,
    /// When the files were last looked for again.
    indexed: Option<Instant>,
    /// The index has been delivered.
    pub files_ready: bool,
    /// Internal clipboard.
    pub clipboard: String,
    /// Status-bar message.
    pub status: Option<Status>,
    /// Layout of the last prepared frame (what is on screen).
    pub frame: FrameLayout,
    /// Exit requested.
    pub should_quit: bool,
    /// Raw sequences for the terminal (OSC 52), drained by the UI loop.
    pub outbox: Vec<String>,
    /// LSP requests, drained by the UI loop.
    pub io_out: Vec<IoRequest>,
    /// Terminal requests, drained by the UI loop.
    pub term_out: Vec<TermRequest>,
    /// Terminal and agent sessions.
    pub terms: Terminals,
    /// Git requests, drained by the UI loop.
    pub git_out: Vec<clycody_git::Request>,
    /// The Git tab.
    pub git: GitState,
    /// Tunnels tab.
    pub tunnels: TunnelState,
    /// Docker tab.
    pub docker: DockerState,
    /// Docker work for the UI loop.
    pub docker_out: Vec<DockerRequest>,
    /// Databases tab.
    pub db: DbState,
    /// Database work for the UI loop.
    pub db_out: Vec<DbRequest>,
    /// Diagnostics per document, sorted by position.
    pub diagnostics: HashMap<DocId, Vec<Diag>>,
    /// Running servers and linters by id: name, and progress text if busy.
    lsp_servers: BTreeMap<String, (String, Option<String>)>,
    /// Selected row in the problems panel.
    pub problem_selected: usize,
    /// Bottom panel.
    pub panel: PanelState,
    /// Places found by the last search.
    pub places: Places,
    /// Open hover popup.
    pub hover: Option<Hover>,
    /// Open question.
    pub prompt: Option<Prompt>,
    pub(crate) bars: Bars,
    /// Find bar.
    pub find: Find,
    /// Workspace search for the UI loop to start.
    pub search_out: Option<SearchRequest>,
    /// Search tab.
    pub search: SearchState,
    /// Moves a path to the trash (tests replace it).
    pub(crate) trash: fn(&Path) -> Result<(), String>,
    /// Open completion popup.
    pub completion: Option<Completion>,
    pub(crate) completion_seq: u64,
    /// Formatting in progress.
    pub(crate) format: Option<Formatting>,
    pub(crate) format_seq: u64,
    /// Formatter for the UI loop to run.
    pub format_out: Option<FormatJob>,
    /// Completion trigger chars per server key; `None` if it cannot complete.
    pub(crate) completion_triggers: HashMap<String, Option<Vec<char>>>,
    /// Fold state per view.
    pub(crate) folds: HashMap<TabId, ViewFolds>,
    /// Markdown preview tabs.
    pub previews: HashMap<TabId, Preview>,
    /// Tab being dragged with the mouse.
    pub tab_drag: Option<TabDrag>,
    /// Tab being moved with the magic key.
    pub magic: Option<crate::magic::Magic>,
    /// When the magic key and Space last went to the next window.
    pub(crate) cycling: Option<Instant>,
    /// Layout from before the magic key resized it.
    pub(crate) resize_undo: Option<crate::magic::Sizes>,
    /// The settings window, when open.
    pub settings_ui: Option<SettingsState>,
    /// Available colour themes.
    pub themes: clycody_theme::ThemeSet,
    /// Theme on screen.
    pub applied_theme: Option<AppliedTheme>,
    /// Last check of the theme file.
    pub(crate) theme_checked: Instant,
    /// The terminal says it shows 24-bit colour.
    pub(crate) env_truecolor: bool,
    /// The terminal ships Nerd Font glyphs.
    pub(crate) env_nerd_font: bool,
    /// Config files, for the settings window to write.
    pub(crate) config_sources: Option<ConfigSources>,
    /// Border just moved from the keyboard, and when.
    pub(crate) border_flash: Option<(Border, Instant)>,
    pub(crate) nav: Nav,
    pub(crate) lsp_pending: HashMap<DocId, Instant>,
    /// Pane where a document last had the focus.
    doc_pane: Option<PaneId>,
    armed: Option<Armed>,
    /// Files to save by themselves, and when.
    pub(crate) autosaves: HashMap<DocId, Instant>,
    drag: Option<Drag>,
    last_click: Option<(Instant, u16, u16, u8)>,
    next_doc: u64,
}

impl App {
    /// App rooted at `root` with the explorer loaded.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            explorer: Explorer::new(&root),
            root,
            ws: Workspace::new(),
            docs: BTreeMap::new(),
            views: HashMap::new(),
            syntax: HashMap::new(),
            structure: HashMap::new(),
            keymap: Keymap::cua(),
            cfg: EditorConfig::default(),
            layout_cfg: LayoutConfig::default(),
            settings: Config::default(),
            server_settings: Config::default(),
            focus: Focus::Explorer,
            palette: None,
            files: Vec::new(),
            bulk_files: Vec::new(),
            index_out: Some(IndexRequest::default()),
            index_id: 0,
            indexed: None,
            files_ready: false,
            clipboard: String::new(),
            status: None,
            frame: FrameLayout::default(),
            should_quit: false,
            outbox: Vec::new(),
            io_out: Vec::new(),
            term_out: Vec::new(),
            terms: Terminals::default(),
            git_out: Vec::new(),
            git: GitState::default(),
            tunnels: TunnelState::default(),
            docker: DockerState::default(),
            docker_out: Vec::new(),
            db: DbState::default(),
            db_out: Vec::new(),
            diagnostics: HashMap::new(),
            lsp_servers: BTreeMap::new(),
            problem_selected: 0,
            panel: PanelState::default(),
            places: Places::default(),
            hover: None,
            prompt: None,
            bars: Bars::default(),
            find: Find::default(),
            search_out: None,
            search: SearchState::default(),
            trash: crate::files::trash,
            completion: None,
            completion_seq: 0,
            format: None,
            format_seq: 0,
            format_out: None,
            completion_triggers: HashMap::new(),
            folds: HashMap::new(),
            previews: HashMap::new(),
            tab_drag: None,
            magic: None,
            cycling: None,
            resize_undo: None,
            settings_ui: None,
            themes: clycody_theme::ThemeSet::builtin(),
            applied_theme: None,
            theme_checked: Instant::now(),
            env_truecolor: crate::appearance::env_truecolor(),
            env_nerd_font: crate::appearance::env_nerd_font(),
            config_sources: None,
            border_flash: None,
            nav: Nav::default(),
            lsp_pending: HashMap::new(),
            doc_pane: None,
            armed: None,
            autosaves: HashMap::new(),
            drag: None,
            last_click: None,
            next_doc: 1,
        }
    }

    // ----- queries -------------------------------------------------------

    /// `(pane, tab, doc)` of the focused pane's active tab.
    pub fn active_editor(&self) -> Option<(PaneId, TabId, DocId)> {
        let pane = self.ws.focused();
        let tab = self.ws.active_tab()?;
        match tab.content {
            TabContent::Document(doc) => Some((pane, tab.id, doc)),
            TabContent::Databases if self.db.area == Area::Sql => {
                Some((pane, tab.id, self.db.sql_doc()?))
            }
            _ => None,
        }
    }

    /// Document edited in `tab` (`None` for previews and tools).
    pub fn doc_of(&self, tab: TabId) -> Option<DocId> {
        self.ws
            .tabs()
            .find(|(_, t)| t.id == tab)
            .and_then(|(_, t)| match t.content {
                TabContent::Document(d) => Some(d),
                TabContent::Databases => self.db.sql_doc(),
                _ => None,
            })
    }

    /// Border being dragged with the mouse.
    pub(crate) fn dragged_border(&self) -> Option<Border> {
        match self.drag {
            Some(Drag::Divider(d)) => Some(Border::Divider(d.node)),
            Some(Drag::Dock(side)) => Some(Border::Dock(side)),
            _ => None,
        }
    }

    /// Name on a tab, and whether it has unsaved changes.
    pub(crate) fn tab_info(&self, content: TabContent) -> TabInfo {
        let Some(doc) = content.doc() else {
            return TabInfo {
                title: self.tool_title(content).unwrap_or_default(),
                dirty: false,
            };
        };
        let name = self.title(doc);
        let preview = matches!(content, TabContent::Preview(_));
        TabInfo {
            title: match theme::file_icon(&name) {
                _ if preview => format!("◉ {name}"),
                Some(icon) => icon.text + &name,
                None => name,
            },
            dirty: !preview && self.docs.get(&doc).is_some_and(DocumentBuffer::is_dirty),
        }
    }

    /// Pane for a document opened from elsewhere: the focused one, unless it
    /// only holds terminals and the like and another does not.
    pub(crate) fn document_pane(&self) -> PaneId {
        let fits = |id: PaneId| {
            self.ws.pane(id).is_some_and(|p| {
                p.tabs.is_empty() || p.tabs.iter().any(|t| t.content.doc().is_some())
            })
        };
        let focused = self.ws.focused();
        let last = self.doc_pane.into_iter();
        [focused]
            .into_iter()
            .chain(last)
            .chain(self.ws.panes().map(|p| p.id))
            .find(|p| fits(*p))
            .unwrap_or(focused)
    }

    /// Puts `text` on the clipboard (OSC 52 and the internal one).
    pub(crate) fn copy_text(&mut self, text: String) {
        self.outbox.push(clipboard::osc52(&text));
        self.clipboard = text;
    }

    /// Tab title: file name (or "untitled").
    pub fn title(&self, doc: DocId) -> String {
        self.docs
            .get(&doc)
            .and_then(|b| b.path())
            .and_then(|p| p.file_name())
            .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    /// Path relative to the root, for display.
    pub fn display_path(&self, doc: DocId) -> String {
        match self.docs.get(&doc).and_then(|b| b.path()) {
            Some(p) => self.relative(p),
            None => "untitled".into(),
        }
    }

    /// `path` relative to the root when inside it, for display.
    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// Language of a document, if known.
    pub fn lang(&self, doc: DocId) -> Option<Lang> {
        match self.docs.get(&doc)?.path() {
            Some(path) => Lang::from_path(path),
            // Text that is no file has the language it was given.
            None => self.syntax.get(&doc).map(|s| s.syntax.lang()),
        }
    }

    fn dirty_docs(&self) -> Vec<DocId> {
        self.docs
            .iter()
            .filter(|(_, b)| b.is_dirty() && b.path().is_some())
            .map(|(id, _)| *id)
            .collect()
    }

    // ----- status --------------------------------------------------------

    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            warn: false,
            at: Instant::now(),
        });
    }

    pub(crate) fn warn(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            warn: true,
            at: Instant::now(),
        });
    }

    /// Expires old status messages. Returns true if something changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.autosave_tick(now) {
            return true;
        }
        // Large documents' folds recompute on the next frame.
        let due = [
            self.fold_deadline(),
            self.preview_deadline(),
            self.structure_deadline(),
        ];
        if due.iter().flatten().any(|t| *t <= now) {
            return true;
        }
        self.docker_tick(now);
        if self.format_tick(now) || self.search_tick(now) || self.check_theme_file(now) {
            return true;
        }
        // A highlighted border fades.
        if self
            .border_flash
            .take_if(|(_, at)| now.duration_since(*at) >= HIGHLIGHT_TTL)
            .is_some()
        {
            return true;
        }
        if self
            .status
            .as_ref()
            .is_some_and(|s| now.duration_since(s.at) >= STATUS_TTL)
        {
            self.status = None;
            return true;
        }
        false
    }

    /// Installs the background file index.
    pub fn set_files(&mut self, files: Vec<String>) {
        self.files = files;
        self.files_ready = true;
        self.refresh_palette();
    }

    /// Installs what index request `id` found, unless a newer one is running.
    pub fn index_done(&mut self, id: u64, index: FileIndex) {
        if id == self.index_id {
            self.bulk_files = index.bulk;
            self.set_files(index.files);
        }
    }

    /// The `limit` files that best match `needle`, with score and matched
    /// chars. Among similar ones the project's win over dependencies and
    /// build output.
    pub(crate) fn rank_files(&self, needle: &str, limit: usize) -> Vec<(i32, Vec<usize>, String)> {
        let best = |files: &[String], penalty| -> Vec<_> {
            let ranked = palette::rank(needle, files, limit).into_iter();
            ranked
                .map(|r| (r.score - penalty, r.positions, files[r.index].clone()))
                .collect()
        };
        let mut all = best(&self.files, 0);
        all.extend(best(&self.bulk_files, BULK_PENALTY));
        all.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
        all.truncate(limit);
        all
    }

    // ----- settings ------------------------------------------------------

    /// Settings in effect.
    pub fn settings(&self) -> &Config {
        &self.settings
    }

    /// Installs the startup settings. Problems go to the status bar.
    pub fn configure(&mut self, loaded: Loaded) {
        self.server_settings = loaded.config.clone();
        self.apply_settings(loaded.config);
        let problems = [loaded.errors, loaded.notices].concat();
        if !problems.is_empty() {
            self.warn(problems.join(" · "));
        }
    }

    /// Lets the settings window save to these files.
    pub fn set_config_sources(&mut self, sources: ConfigSources) {
        self.config_sources = Some(sources);
        // User themes live next to the user config.
        self.reload_themes();
    }

    /// Installs reloaded settings, or keeps the current ones if a file is broken.
    pub fn reload_config(&mut self, loaded: Loaded) {
        // The settings window already applied its own writes.
        if loaded.errors.is_empty() && loaded.notices.is_empty() && loaded.config == self.settings {
            return;
        }
        if !loaded.errors.is_empty() {
            self.warn(format!(
                "{} — keeping the previous settings",
                loaded.errors.join(" · ")
            ));
            return;
        }
        let restart = self.server_settings.servers_differ(&loaded.config);
        self.status = None;
        self.apply_settings(loaded.config);
        // A theme problem found while applying stays on screen.
        if self.status.as_ref().is_some_and(|s| s.warn) {
            return;
        }
        if !loaded.notices.is_empty() {
            self.warn(loaded.notices.join(" · "));
        } else if restart {
            self.warn("Settings reloaded — restart clycody to apply the [lsp] and [lint] changes");
        } else {
            self.info("Settings reloaded");
        }
    }

    fn ask_index(&mut self, hide_ignored: bool, again: bool) {
        self.index_id += 1;
        self.index_out = Some(IndexRequest {
            id: self.index_id,
            hide_ignored,
            again,
        });
    }

    fn apply_settings(&mut self, new: Config) {
        // Only a changed setting moves a dock: the user may have resized it.
        if new.layout.left_dock_width != self.settings.layout.left_dock_width {
            self.ws.left.size = new.layout.left_dock_width;
        }
        if new.layout.bottom_dock_height != self.settings.layout.bottom_dock_height {
            self.ws.bottom.size = new.layout.bottom_dock_height;
        }
        let hide_ignored = new.files.hide_ignored;
        if hide_ignored != self.settings.files.hide_ignored {
            self.explorer.set_hide_ignored(hide_ignored);
            self.ask_index(hide_ignored, false);
        }
        self.keymap = new.keymap.clone();
        self.cfg = EditorConfig::from(&new.editor);
        self.layout_cfg = new.layout.limits;
        self.settings = new;
        self.apply_theme();
        // The command palette shows key bindings.
        self.refresh_palette();
    }

    // ----- documents -----------------------------------------------------

    /// Opens `path` in the focused pane (reusing an open document).
    pub fn open_path(&mut self, path: &Path) -> Result<TabId, String> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        if abs.is_dir() {
            return Err(format!("{} is a directory", abs.display()));
        }
        let canon = abs.canonicalize().unwrap_or_else(|_| abs.clone());
        let existing = self
            .docs
            .iter()
            .find(|(_, b)| {
                b.path()
                    .is_some_and(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()) == canon)
            })
            .map(|(id, _)| *id);
        let doc = match existing {
            Some(d) => d,
            None => {
                let id = DocId(self.next_doc);
                let buf = DocumentBuffer::open(id, &canon)
                    .map_err(|e| format!("{}: {e}", abs.display()))?;
                self.next_doc += 1;
                self.docs.insert(id, buf);
                self.attach_language(id);
                id
            }
        };
        let pane = self.document_pane();
        let tab = self
            .ws
            .open(pane, TabContent::Document(doc))
            .ok_or("no focused pane")?;
        self.views.entry(tab).or_insert(View {
            reveal: true,
            ..Default::default()
        });
        self.focus = Focus::Editor;
        self.explorer.reveal(&canon);
        Ok(tab)
    }

    /// Parses `doc` if it changed since the last time.
    pub(crate) fn sync_syntax(&mut self, doc: DocId) {
        let (Some(buf), Some(s)) = (self.docs.get(&doc), self.syntax.get_mut(&doc)) else {
            return;
        };
        if s.parsed != Some(buf.version()) {
            s.syntax.parse(buf.rope());
            s.parsed = Some(buf.version());
        }
    }

    /// Sets up highlighting and the language server for `doc`'s path.
    pub(crate) fn attach_language(&mut self, doc: DocId) {
        self.structure.remove(&doc);
        let path = self.docs.get(&doc).and_then(|b| b.path());
        match path.and_then(Lang::from_path).and_then(Syntax::new) {
            Some(syntax) => {
                let state = DocSyntax {
                    syntax,
                    parsed: None,
                };
                self.syntax.insert(doc, state);
            }
            None => {
                self.syntax.remove(&doc);
                self.structure.remove(&doc);
            }
        }
        self.lsp_request(doc, |path, buf| LspCommand::DidOpen {
            path,
            language_id: String::new(),
            version: lsp_version(buf),
            text: buf.text(),
        });
    }

    /// A new text that is no file, in `lang`.
    pub(crate) fn new_text(&mut self, lang: Lang) -> DocId {
        let id = DocId(self.next_doc);
        self.next_doc += 1;
        self.docs.insert(id, DocumentBuffer::new(id));
        if let Some(syntax) = Syntax::new(lang) {
            let parsed = None;
            self.syntax.insert(id, DocSyntax { syntax, parsed });
        }
        id
    }

    /// Makes the next [`close_tab`](Self::close_tab) of `tab` discard changes.
    pub(crate) fn arm_close(&mut self, tab: TabId) {
        self.armed = Some(Armed::Close(tab));
    }

    /// Asks for the reload of `tab` to be repeated. Returns whether it was.
    pub(crate) fn confirm_reload(&mut self, tab: TabId, why: &str) -> bool {
        let sure = self.armed.take() == Some(Armed::Reload(tab));
        if !sure {
            self.armed = Some(Armed::Reload(tab));
            self.warn(format!("{why} — reload again to confirm"));
        }
        sure
    }

    /// Cancels a pending "again to confirm".
    pub(crate) fn disarm(&mut self) {
        self.armed = None;
    }

    /// Writes `doc` to its file and tells git and the language server.
    pub(crate) fn write(&mut self, doc: DocId) -> Result<(), String> {
        let buf = self.docs.get_mut(&doc).ok_or("the file is closed")?;
        buf.save().map_err(|e| e.to_string())?;
        self.autosaves.remove(&doc);
        self.git_refresh();
        // The server must see the saved text before `didSave`.
        self.flush_change(doc);
        self.lsp_request(doc, |path, _| LspCommand::DidSave { path });
        Ok(())
    }

    pub(crate) fn save(&mut self, doc: DocId) -> bool {
        let shown = self.display_path(doc);
        let result = self.write(doc);
        match &result {
            Ok(()) => self.info(format!("Saved {shown}")),
            Err(e) => self.warn(format!("Save failed: {e}")),
        }
        result.is_ok()
    }

    pub(crate) fn close_tab(&mut self, pane: PaneId, tab: TabId) {
        if self.preview_doc(tab).is_some() {
            self.ws.close(pane, tab);
            self.previews.remove(&tab);
            return;
        }
        let mut tabs = self.ws.tabs();
        let content = tabs.find(|(_, t)| t.id == tab).map(|(_, t)| t.content);
        drop(tabs);
        let Some(doc) = content.and_then(TabContent::doc) else {
            return self.close_tool(pane, tab);
        };
        let shared = self
            .ws
            .tabs()
            .filter(|(_, t)| t.content == TabContent::Document(doc))
            .count()
            > 1;
        if !shared {
            self.autosave(doc);
        }
        let dirty = self.docs.get(&doc).is_some_and(DocumentBuffer::is_dirty);
        if dirty && !shared && self.armed != Some(Armed::Close(tab)) {
            self.armed = Some(Armed::Close(tab));
            self.warn(format!(
                "{} has unsaved changes — close again to discard (Ctrl+S saves)",
                self.title(doc)
            ));
            return;
        }
        self.armed = None;
        self.ws.close(pane, tab);
        self.views.remove(&tab);
        if !shared {
            // Previews never outlive the last editor of their document.
            self.close_previews(doc);
            self.lsp_request(doc, |path, _| LspCommand::DidClose { path });
            self.lsp_pending.remove(&doc);
            self.diagnostics.remove(&doc);
            self.autosaves.remove(&doc);
            self.docs.remove(&doc);
            self.syntax.remove(&doc);
        }
    }

    /// Closes a terminal, agent or other tab without a document.
    fn close_tool(&mut self, pane: PaneId, tab: TabId) {
        let tabs = self.ws.pane(pane).map(|p| p.tabs.as_slice());
        let Some(content) = tabs
            .and_then(|t| t.iter().find(|t| t.id == tab))
            .map(|t| t.content)
        else {
            return;
        };
        if let Some(name) = self.running_agent(content) {
            if self.armed != Some(Armed::Close(tab)) {
                let warning = format!("{name} is still running — close again to end it");
                self.armed = Some(Armed::Close(tab));
                return self.warn(warning);
            }
        }
        self.armed = None;
        match content {
            TabContent::Session(n) => self.close_session(clycody_term::TermId(n)),
            _ => {
                self.ws.close(pane, tab);
            }
        }
    }

    // ----- editing -------------------------------------------------------

    pub(crate) fn apply_change(&mut self, tab: TabId, doc: DocId, change: Change, typing: bool) {
        let Some(buf) = self.docs.get_mut(&doc) else {
            return;
        };
        // The buffer normalizes CRLF; do it up front so tree-sitter sees the same bytes.
        let edits: Vec<Edit> = change
            .edits
            .into_iter()
            .map(|e| Edit {
                text: e.text.replace("\r\n", "\n"),
                ..e
            })
            .collect();
        let before = buf.rope().clone();
        let shifts = line_shifts(&before, &edits);
        let res = if typing {
            buf.apply_typing(EditSource::User, edits.clone())
        } else {
            buf.apply(EditSource::User, edits.clone())
        };
        if let Err(e) = res {
            self.warn(format!("Edit rejected: {e}"));
            return;
        }
        if let Some(s) = self.syntax.get_mut(&doc) {
            s.syntax.edit(&clycody_syntax::input_edits(&before, &edits));
        }
        self.shift_structure(doc, &edits);
        self.doc_changed(doc);
        if shifts.iter().any(|s| s.removed != s.added) {
            self.shift_folds(doc, &shifts);
        }
        let others: Vec<TabId> = self
            .ws
            .tabs()
            .filter(|(_, t)| t.id != tab && t.content == TabContent::Document(doc))
            .map(|(_, t)| t.id)
            .collect();
        for other in others {
            if let Some(v) = self.views.get_mut(&other) {
                for e in &edits {
                    v.sel.anchor = shift(v.sel.anchor, e);
                    v.sel.head = shift(v.sel.head, e);
                }
            }
        }
        if let Some(v) = self.views.get_mut(&tab) {
            v.sel = change.selection;
            v.reveal = true;
        }
    }

    pub(crate) fn set_selection(&mut self, tab: TabId, sel: Selection) {
        if let Some(v) = self.views.get_mut(&tab) {
            v.sel = sel;
            v.reveal = true;
        }
    }

    pub(crate) fn selected_text(&self) -> Option<(TabId, DocId, Selection, String)> {
        let (_, tab, doc) = self.active_editor()?;
        let sel = self.views.get(&tab)?.sel;
        let buf = self.docs.get(&doc)?;
        Some((tab, doc, sel, buf.slice(sel.range())))
    }

    fn copy(&mut self, cut: bool) {
        let Some((tab, doc, sel, text)) = self.selected_text() else {
            return;
        };
        let (text, range_sel) = if sel.is_empty() {
            // No selection: whole line, like VS Code.
            let Some(buf) = self.docs.get(&doc) else {
                return;
            };
            let line = Selection::line_at(buf, sel.head);
            let mut t = buf.slice(line.range());
            if !t.ends_with('\n') {
                t.push('\n');
            }
            (t, line)
        } else {
            (text, sel)
        };
        self.copy_text(text);
        if cut && !range_sel.is_empty() {
            let change = Change {
                edits: vec![Edit::delete(range_sel.range())],
                selection: Selection::point(range_sel.range().start),
            };
            self.apply_change(tab, doc, change, false);
        }
    }

    fn paste_text(&mut self, text: &str) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let Some(sel) = self.views.get(&tab).map(|v| v.sel) else {
            return;
        };
        let change = clycody_core::ops::insert_text(sel, text);
        self.apply_change(tab, doc, change, false);
    }

    // ----- actions -------------------------------------------------------

    /// Runs a canonical action.
    pub fn run(&mut self, action: Action) {
        if !matches!(
            action,
            Action::AppQuit | Action::TabClose | Action::TabReload | Action::MagicKey
        ) {
            self.armed = None;
        }
        let editor = self.active_editor();
        match action {
            Action::PaletteFiles => self.open_palette(""),
            Action::PaletteCommands => self.open_palette(">"),
            Action::PaletteGotoLine => self.open_palette(":"),
            Action::CommandCenter => self.open_palette_with(Palette::everything()),
            Action::FileSave => match editor {
                Some((_, _, doc)) if self.db.sql_doc() == Some(doc) => {
                    self.info("The SQL stays here until clycody closes");
                }
                Some((_, _, doc)) => self.save_formatted(doc),
                None => self.warn("Nothing to save"),
            },
            Action::FileSaveAll => {
                let dirty = self.dirty_docs();
                let n = dirty.iter().filter(|d| self.save(**d)).count();
                self.info(format!("Saved {n} file(s)"));
            }
            Action::FileNew => self.ask_create(false),
            Action::FolderNew => self.ask_create(true),
            Action::FileRename => self.ask_rename(),
            Action::FileDelete => self.ask_delete(),
            Action::AppQuit => {
                self.autosave_all();
                let dirty = self.dirty_docs().len();
                if dirty == 0 || self.armed == Some(Armed::Quit) {
                    self.should_quit = true;
                } else {
                    self.armed = Some(Armed::Quit);
                    self.warn(format!(
                        "{dirty} unsaved file(s) — Ctrl+Q again to quit without saving"
                    ));
                }
            }
            Action::DockToggleLeft => {
                self.ws.left.open = !self.ws.left.open;
                if !self.ws.left.open && self.focus == Focus::Explorer {
                    self.focus = Focus::Editor;
                }
            }
            Action::DockToggleBottom => {
                self.ws.bottom.open = !self.ws.bottom.open;
                if !self.ws.bottom.open && self.focus == Focus::Panel {
                    self.focus = Focus::Editor;
                }
            }
            Action::MinimapToggle => self.cfg.minimap = !self.cfg.minimap,
            Action::FocusExplorer => {
                self.ws.left.open = true;
                self.focus = Focus::Explorer;
            }
            Action::FocusEditor => self.focus = Focus::Editor,
            Action::FocusNext => self.focus_next(),
            Action::SplitVertical | Action::SplitHorizontal => {
                let axis = if action == Action::SplitVertical {
                    Axis::Vertical
                } else {
                    Axis::Horizontal
                };
                let src = editor.and_then(|(_, t, _)| self.views.get(&t).copied());
                let content = self.ws.active_tab().map(|t| t.content);
                self.ws.split_focused(axis);
                if let Some(c @ TabContent::Session(_)) = content {
                    return self.split_session(c);
                }
                if let (Some(tab), Some(v)) = (self.ws.active_tab().map(|t| t.id), src) {
                    self.views.insert(tab, View { reveal: true, ..v });
                }
                self.focus = Focus::Editor;
            }
            Action::FocusLeft | Action::FocusRight | Action::FocusUp | Action::FocusDown => {
                let dir = match action {
                    Action::FocusLeft => Direction::Left,
                    Action::FocusRight => Direction::Right,
                    Action::FocusUp => Direction::Up,
                    _ => Direction::Down,
                };
                let rects = self.frame.pane_rects();
                let leaving_panel = self.focus == Focus::Panel && dir == Direction::Up;
                let moved = leaving_panel || self.ws.focus_direction(dir, &rects);
                self.focus = match dir {
                    Direction::Left if !moved && self.ws.left.open => Focus::Explorer,
                    Direction::Down if !moved && self.ws.bottom.open => Focus::Panel,
                    _ => Focus::Editor,
                };
            }
            Action::TabClose => {
                let pane = self.ws.focused();
                match self.ws.active_tab().map(|t| t.id) {
                    Some(tab) => self.close_tab(pane, tab),
                    None => {
                        self.ws.remove_pane(pane);
                    }
                }
            }
            Action::TabNext => self.ws.cycle_tab(1),
            Action::TabPrev => self.ws.cycle_tab(-1),
            Action::EditUndo | Action::EditRedo => {
                let Some((_, tab, doc)) = editor else { return };
                let Some(buf) = self.docs.get_mut(&doc) else {
                    return;
                };
                let lines_before = buf.len_lines();
                let r = if action == Action::EditUndo {
                    buf.undo()
                } else {
                    buf.redo()
                };
                // Undo does not say where lines moved: keep folds only if
                // the line count is unchanged.
                if buf.len_lines() != lines_before {
                    let tabs: Vec<TabId> = self
                        .folds
                        .keys()
                        .copied()
                        .filter(|t| self.doc_of(*t) == Some(doc))
                        .collect();
                    for t in tabs {
                        if let Some(f) = self.folds.get_mut(&t) {
                            f.state.expand_all();
                        }
                    }
                }
                if let Some(s) = self.syntax.get_mut(&doc) {
                    s.syntax.invalidate();
                    s.parsed = None;
                }
                // Undo does not say what moved.
                self.structure.remove(&doc);
                if r.is_some() {
                    self.doc_changed(doc);
                }
                match r {
                    Some(r) => self.set_selection(tab, Selection::point(r.cursor)),
                    None => self.info(if action == Action::EditUndo {
                        "Nothing to undo"
                    } else {
                        "Nothing to redo"
                    }),
                }
            }
            Action::EditCopy if self.active_preview().is_some() => {
                let (_, tab, _) = self.active_preview().expect("checked");
                self.copy_preview(tab);
            }
            Action::EditSelectAll if self.active_preview().is_some() => {
                let (_, tab, _) = self.active_preview().expect("checked");
                self.select_all_preview(tab);
            }
            Action::EditCopy if self.shown_session().is_some() => self.terminal_copy(),
            Action::EditPaste if self.shown_session().is_some() => self.terminal_paste(),
            Action::EditCopy => self.copy(false),
            Action::EditCut => self.copy(true),
            Action::EditPaste => {
                let text = self.clipboard.clone();
                if !text.is_empty() {
                    self.paste_text(&text);
                }
            }
            Action::EditSelectAll => {
                if let Some((_, tab, doc)) = editor {
                    let all = Selection::all(&self.docs[&doc]);
                    self.set_selection(tab, all);
                }
            }
            Action::FindOpen => self.open_find(false),
            Action::FindReplace => self.open_find(true),
            Action::FindNext => self.find_step(true),
            Action::FindPrev => self.find_step(false),
            Action::SearchWorkspace => self.open_search(),
            Action::ProblemNext => self.goto_problem(true),
            Action::ProblemPrev => self.goto_problem(false),
            Action::PanelProblems => self.show_panel(Panel::Problems),
            Action::PanelPlaces => self.show_panel(Panel::Places),
            Action::LspGotoDef => self.ask(RequestKind::Definition),
            Action::LspRefs => self.ask(RequestKind::References),
            Action::LspHover => self.ask(RequestKind::Hover),
            Action::LspComplete => self.complete(true, None),
            Action::EditFormat => self.format_document(false),
            Action::BracketMatch => self.match_bracket(),
            Action::FoldToggle => self.toggle_fold(),
            Action::MagicKey => self.start_magic(MagicMode::Move),
            Action::TabReload => self.reload_tab(),
            Action::TabSwap => self.start_swap(),
            Action::GroupResize => self.start_resize(),
            Action::ZoomToggle => self.toggle_zoom(),
            Action::TabMoveLeft => self.move_tab_dir(Direction::Left),
            Action::TabMoveRight => self.move_tab_dir(Direction::Right),
            Action::TabMoveUp => self.move_tab_dir(Direction::Up),
            Action::TabMoveDown => self.move_tab_dir(Direction::Down),
            Action::TabMovePrev => self.reorder_tab(-1),
            Action::TabMoveNext => self.reorder_tab(1),
            Action::ResizeLeft => self.resize_dir(Direction::Left),
            Action::ResizeRight => self.resize_dir(Direction::Right),
            Action::ResizeUp => self.resize_dir(Direction::Up),
            Action::ResizeDown => self.resize_dir(Direction::Down),
            Action::LayoutEqualize => self.equalize(),
            Action::TerminalToggle => self.toggle_terminal(),
            Action::TerminalNew => self.new_terminal(),
            Action::AgentsToggle => self.toggle_agents(),
            Action::AgentsFocus => self.focus_agents(),
            Action::AgentNew => self.new_agent(),
            Action::GitToggle => self.toggle_git(),
            Action::TunnelsToggle => self.toggle_tunnels(),
            Action::DockerToggle => self.toggle_docker(),
            Action::DatabasesRun => self.db_run(),
            Action::DatabasesToggle => self.toggle_databases(),
            Action::GitCommit => self.ask_commit(),
            Action::TerminalCopy => self.terminal_copy(),
            Action::TerminalPaste => self.terminal_paste(),
            Action::ThemeSelect => self.open_settings_query("color theme"),
            Action::ThemeNew => self.new_theme_file(),
            Action::ThemesReload => {
                self.reload_themes();
                if self.themes.errors.is_empty() {
                    let n = self.theme_list().len();
                    self.info(format!("{n} themes"));
                }
            }
            Action::SettingsOpen => self.open_settings(false),
            Action::SettingsShortcuts => self.open_settings(true),
            Action::SettingsUserFile => self.open_settings_file(Layer::User),
            Action::SettingsWorkspaceFile => self.open_settings_file(Layer::Project),
            Action::MarkdownPreviewSide => self.toggle_preview(true),
            Action::MarkdownPreview => self.toggle_preview(false),
            Action::FoldAll => self.fold_all(true),
            Action::UnfoldAll => self.fold_all(false),
            Action::NavBack => self.go_back(),
            Action::EditDeleteLine => {
                if let Some((_, tab, doc)) = editor {
                    let sel = self.views[&tab].sel;
                    let change = clycody_core::ops::delete_lines(&self.docs[&doc], sel);
                    self.apply_change(tab, doc, change, false);
                }
            }
        }
    }

    // ----- language servers ----------------------------------------------

    /// LSP language id of a document (`None` for plain text). It does not
    /// need a grammar.
    pub fn language_id(&self, doc: DocId) -> Option<&'static str> {
        let path = self.docs.get(&doc)?.path()?;
        let lang = Lang::from_path(path)?;
        if lang == Lang::JavaScript && path.extension().is_some_and(|e| e == "jsx") {
            return Some("javascriptreact");
        }
        Some(lang.id())
    }

    /// Servers running for the active document, or what one is busy with.
    pub fn lsp_status(&self) -> Option<String> {
        let (_, _, doc) = self.active_editor()?;
        let wanted = self.server_settings.servers(self.language_id(doc)?);
        let running = wanted.iter().filter_map(|s| self.lsp_servers.get(&s.id));
        let (names, progress): (Vec<&str>, Vec<_>) =
            running.map(|(name, p)| (name.as_str(), p.as_ref())).unzip();
        if let Some(text) = progress.into_iter().flatten().next() {
            return Some(text.clone());
        }
        (!names.is_empty()).then(|| names.join(", "))
    }

    /// Queues an LSP command for `doc` (no-op for plain text / pathless docs).
    /// `DidOpen` gets its `language_id` filled in here.
    pub(crate) fn lsp_request(
        &mut self,
        doc: DocId,
        make: impl FnOnce(PathBuf, &DocumentBuffer) -> LspCommand,
    ) {
        let Some(id) = self.language_id(doc) else {
            return;
        };
        let Some(buf) = self.docs.get(&doc) else {
            return;
        };
        let Some(path) = buf.path().map(Path::to_path_buf) else {
            return;
        };
        let cmd = match make(path, buf) {
            LspCommand::DidOpen {
                path,
                version,
                text,
                ..
            } => LspCommand::DidOpen {
                path,
                language_id: id.to_string(),
                version,
                text,
            },
            other => other,
        };
        self.io_out.push(IoRequest {
            language_id: id.to_string(),
            cmd,
        });
    }

    fn doc_changed(&mut self, doc: DocId) {
        self.plan_autosave(doc);
        if let Some(id) = self.language_id(doc) {
            let delay = self.settings.lsp_debounce(id).unwrap_or(LSP_DEBOUNCE);
            // Trailing debounce: the timer restarts on every edit.
            self.lsp_pending.insert(doc, Instant::now() + delay);
        }
    }

    fn send_change(&mut self, doc: DocId) {
        self.lsp_request(doc, |path, buf| LspCommand::DidChange {
            path,
            version: lsp_version(buf),
            text: buf.text(),
        });
    }

    /// Sends `doc`'s pending change now.
    pub(crate) fn flush_change(&mut self, doc: DocId) {
        if self.lsp_pending.remove(&doc).is_some() {
            self.send_change(doc);
        }
    }

    /// Emits the debounced `didChange`s that are due at `now`.
    pub fn flush_lsp(&mut self, now: Instant) {
        let due: Vec<DocId> = self
            .lsp_pending
            .iter()
            .filter(|(_, t)| **t <= now)
            .map(|(d, _)| *d)
            .collect();
        for doc in due {
            self.lsp_pending.remove(&doc);
            self.send_change(doc);
        }
    }

    /// Earliest pending debounce deadline.
    pub fn next_deadline(&self) -> Option<Instant> {
        [
            self.lsp_pending.values().min().copied(),
            self.fold_deadline(),
            self.preview_deadline(),
            self.structure_deadline(),
            self.search_deadline(),
            self.format_deadline(),
            self.docker_deadline(),
            self.autosave_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn doc_by_path(&self, path: &Path) -> Option<DocId> {
        let want = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.docs
            .iter()
            .find(|(_, b)| {
                b.path()
                    .is_some_and(|p| p == want || p.canonicalize().is_ok_and(|c| c == want))
            })
            .map(|(id, _)| *id)
    }

    /// Applies an event from a language server.
    pub fn handle_lsp(&mut self, ev: LspEvent) {
        match ev {
            LspEvent::Ready {
                server,
                server_id,
                completion_triggers,
                ..
            } => {
                self.completion_triggers
                    .insert(server_id.clone(), completion_triggers);
                if is_server(&server_id) {
                    self.info(format!("{server} ready"));
                }
                // Linters are known by the name used in the settings.
                let name = if is_server(&server_id) {
                    server
                } else {
                    server_id.clone()
                };
                self.lsp_servers.insert(server_id, (name, None));
            }
            LspEvent::Response { id, result } if self.is_completion_reply(id) => {
                self.completed(result.map(|r| match r {
                    Reply::Completion {
                        items,
                        incomplete,
                        encoding,
                    } => (items, incomplete, encoding),
                    _ => (Vec::new(), false, PositionEncoding::Utf16),
                }));
            }
            LspEvent::Response { id, result } if self.is_format_reply(id) => {
                self.format_reply(id, result);
            }
            LspEvent::Response { id, result } => self.answered(id, result),
            LspEvent::Status { server_id, message } => {
                let (_, progress) = self
                    .lsp_servers
                    .entry(server_id.clone())
                    .or_insert((server_id, None));
                *progress = Some(message).filter(|m| !m.is_empty());
            }
            LspEvent::Unavailable {
                server_id, command, ..
            } => {
                let section = if is_server(&server_id) {
                    "Languages"
                } else {
                    "Linting"
                };
                self.info(format!(
                    "{command} not found: Settings > {section} says how to install it"
                ));
            }
            LspEvent::Exited { server_id, error } => {
                self.lsp_servers.remove(&server_id);
                // What it found can no longer be checked.
                self.diagnostics.retain(|_, list| {
                    list.retain(|d| d.server != server_id);
                    !list.is_empty()
                });
                let mut what = server_id.clone();
                if is_server(&server_id) {
                    self.nav.asked = None;
                    self.completion = None;
                    self.completion_triggers.remove(&server_id);
                    what.push_str(" language server");
                }
                if let Some(e) = error {
                    self.warn(format!("{what} stopped: {e}"));
                }
            }
            LspEvent::Diagnostics {
                server_id,
                path,
                diagnostics,
                encoding,
                ..
            } => {
                let Some(doc) = self.doc_by_path(&path) else {
                    return;
                };
                let buf = &self.docs[&doc];
                let pos = |p| nav::resolve(buf, p, encoding);
                let mut list: Vec<Diag> = diagnostics
                    .into_iter()
                    .map(|d| {
                        let (line, col, start) = pos(d.range.start);
                        let (_, _, end) = pos(d.range.end);
                        Diag {
                            range: CharRange::new(start, end.max(start)),
                            severity: d.severity,
                            message: d.message,
                            source: d.source,
                            code: d.code,
                            server: server_id.clone(),
                            line,
                            col,
                        }
                    })
                    .collect();
                // Each server replaces only what it said before.
                let old = self.diagnostics.remove(&doc).unwrap_or_default();
                list.extend(old.into_iter().filter(|d| d.server != server_id));
                list.sort_by_key(|d| (d.range.start, d.severity));
                if !list.is_empty() {
                    self.diagnostics.insert(doc, list);
                }
                self.problem_selected = self
                    .problem_selected
                    .min(self.problems().len().saturating_sub(1));
            }
        }
    }

    /// Diagnostic under the active editor's cursor (most severe first).
    pub fn diag_at_cursor(&self) -> Option<&Diag> {
        let (_, tab, doc) = self.active_editor()?;
        let head = self.views.get(&tab)?.sel.head;
        self.diagnostics
            .get(&doc)?
            .iter()
            .filter(|d| d.range.start <= head && head <= d.range.end)
            .min_by_key(|d| d.severity)
    }

    /// Every diagnostic, grouped by file path then position (problems panel order).
    pub fn problems(&self) -> Vec<(DocId, &Diag)> {
        let mut docs: Vec<DocId> = self.diagnostics.keys().copied().collect();
        docs.sort_by_key(|d| self.display_path(*d));
        docs.into_iter()
            .flat_map(|d| self.diagnostics[&d].iter().map(move |x| (d, x)))
            .collect()
    }

    /// `(errors, warnings)` in `doc`.
    pub fn diag_counts(&self, doc: DocId) -> (usize, usize) {
        count_severities(self.diagnostics.get(&doc).into_iter().flatten())
    }

    /// `(errors, warnings)` in every document.
    pub fn problem_totals(&self) -> (usize, usize) {
        count_severities(self.diagnostics.values().flatten())
    }

    fn goto_problem(&mut self, forward: bool) {
        let Some((_, tab, doc)) = self.active_editor() else {
            return;
        };
        let Some(list) = self.diagnostics.get(&doc).filter(|l| !l.is_empty()) else {
            self.info("No problems in this file");
            return;
        };
        let head = self.views[&tab].sel.head;
        let target = if forward {
            list.iter()
                .find(|d| d.range.start > head)
                .unwrap_or(&list[0])
        } else {
            list.iter()
                .rev()
                .find(|d| d.range.start < head)
                .unwrap_or(&list[list.len() - 1])
        };
        let (start, msg) = (
            target.range.start,
            target
                .message
                .lines()
                .next()
                .unwrap_or_default()
                .to_string(),
        );
        self.set_selection(tab, Selection::point(start));
        self.info(msg);
    }

    /// Opens problem `index` of [`problems`](Self::problems) and jumps to it.
    pub fn open_problem(&mut self, index: usize) {
        let Some((doc, start)) = self.problems().get(index).map(|(d, x)| (*d, x.range.start))
        else {
            return;
        };
        self.problem_selected = index;
        let Some(path) = self
            .docs
            .get(&doc)
            .and_then(|b| b.path())
            .map(Path::to_path_buf)
        else {
            return;
        };
        if let Ok(tab) = self.open_path(&path) {
            self.set_selection(tab, Selection::point(start));
        }
    }

    // ----- palette -------------------------------------------------------

    fn open_palette(&mut self, prefix: &str) {
        self.open_palette_with(Palette::with_prefix(prefix));
    }

    fn open_palette_with(&mut self, palette: Palette) {
        let return_focus = self.palette.as_ref().map_or(self.focus, |p| p.return_focus);
        self.palette = Some(PaletteState {
            palette,
            items: Vec::new(),
            return_focus,
            rect: Rect::default(),
            visible: PALETTE_ROWS,
            bar: Rect::default(),
            quick: None,
        });
        // Other programs make files too: look again, showing those known.
        let recent = self.indexed.is_some_and(|t| t.elapsed() < INDEX_AGAIN);
        if self.files_ready && !recent {
            self.indexed = Some(Instant::now());
            self.ask_index(self.settings.files.hide_ignored, true);
        }
        self.refresh_palette();
    }

    pub(crate) fn close_palette(&mut self) {
        if let Some(p) = self.palette.take() {
            self.focus = p.return_focus;
        }
    }

    fn refresh_palette(&mut self) {
        let Some(state) = self.palette.as_ref() else {
            return;
        };
        let needle = state.palette.needle().to_string();
        let items = match state.palette.mode() {
            Mode::Files if !self.files_ready => vec![info_item("Indexing workspace files…")],
            Mode::Files => self
                .rank_files(&needle, 200)
                .into_iter()
                .map(|(_, positions, path)| PaletteItem {
                    label: path.clone(),
                    detail: String::new(),
                    positions,
                    action: PaletteAction::OpenFile(path),
                })
                .collect(),
            Mode::Commands => {
                let titles: Vec<&str> = Action::ALL.iter().map(|a| a.title()).collect();
                palette::rank(&needle, &titles, 200)
                    .into_iter()
                    .map(|r| PaletteItem {
                        positions: r.positions,
                        ..self.command_item(Action::ALL[r.index])
                    })
                    .collect()
            }
            Mode::Everything => self.center_items(&needle),
            Mode::GotoLine => match state.palette.goto_target() {
                Some((l, c)) => vec![PaletteItem {
                    label: format!("Go to line {}, column {}", l + 1, c + 1),
                    detail: String::new(),
                    positions: Vec::new(),
                    action: PaletteAction::GotoLine(l, c),
                }],
                None => vec![info_item("Type a line number, optionally :column")],
            },
        };
        if let Some(state) = self.palette.as_mut() {
            state.items = items;
            state.palette.selected = state
                .palette
                .selected
                .min(state.items.len().saturating_sub(1));
        }
        // Off a section title.
        self.palette_move(0);
    }

    fn execute_palette(&mut self, index: usize) {
        let Some(item) = self
            .palette
            .as_ref()
            .and_then(|p| p.items.get(index))
            .cloned()
        else {
            return;
        };
        match item.action {
            PaletteAction::None | PaletteAction::Heading => {}
            a @ (PaletteAction::GoToTab(..)
            | PaletteAction::Setting(_)
            | PaletteAction::Theme(_)) => self.run_center(a),
            PaletteAction::OpenFile(rel) => {
                self.close_palette();
                let path = self.root.join(&rel);
                if let Err(e) = self.open_path(&path) {
                    self.warn(e);
                }
            }
            PaletteAction::Run(a) => {
                self.close_palette();
                self.run(a);
            }
            PaletteAction::GotoLine(line, col) => {
                self.close_palette();
                if let Some((_, tab, doc)) = self.active_editor() {
                    let pos = self.docs[&doc].line_col_to_char(line, col);
                    self.set_selection(tab, Selection::point(pos));
                    self.focus = Focus::Editor;
                }
            }
        }
    }

    fn palette_key(&mut self, key: KeyInput) -> bool {
        if self.quick_key(key) {
            return true;
        }
        let center = self.in_center();
        let Some(state) = self.palette.as_mut() else {
            return false;
        };
        let visible = state.visible;
        let m = key.chord.mods;
        match key.chord.key {
            Key::Esc => self.close_palette(),
            Key::Enter => {
                let i = state.palette.selected;
                self.execute_palette(i);
            }
            Key::Up => self.palette_move(-1),
            Key::Down => self.palette_move(1),
            Key::PageUp => self.palette_move(-(visible as isize)),
            Key::PageDown => self.palette_move(visible as isize),
            Key::Tab | Key::BackTab if center => {
                self.palette_section(key.chord.key == Key::Tab && !m.shift);
            }
            Key::Backspace if !m.ctrl && !m.alt => {
                if !state.palette.backspace() {
                    self.close_palette();
                } else {
                    self.refresh_palette();
                }
            }
            Key::Backspace => {
                state.palette.query.clear();
                self.refresh_palette();
            }
            _ => match key.text {
                Some(c) => {
                    state.palette.push(&c.to_string());
                    self.refresh_palette();
                }
                None => return false,
            },
        }
        true
    }

    // ----- input ---------------------------------------------------------

    /// Handles one input event.
    pub fn handle(&mut self, ev: InputEvent) {
        match ev {
            InputEvent::Key(k) => self.handle_key(k),
            InputEvent::Mouse(m) => self.handle_mouse(m),
            InputEvent::Paste(text) => {
                self.magic = None;
                self.hover = None;
                self.completion = None;
                if self.prompt.is_some() {
                    self.prompt_paste(&text);
                } else if let Some(p) = self.palette.as_mut() {
                    p.palette.push(&text.replace(['\n', '\r'], " "));
                    self.refresh_palette();
                } else if self.terminal_has_keys() {
                    self.terminal_paste_text(&text);
                } else if self.find_has_keys() {
                    self.find_paste(&text);
                } else if self.search_has_keys() {
                    self.search_paste(&text);
                } else if self.focus == Focus::Editor {
                    self.paste_text(&text);
                }
            }
            InputEvent::Resize(..) => {}
        }
    }

    fn handle_key(&mut self, key: KeyInput) {
        if key.chord.key == Key::Esc && self.cancel_tab_drag() {
            return;
        }
        if self.settings_ui.is_some() {
            return self.settings_key(key);
        }
        if self.prompt.is_some() {
            return self.prompt_key(key);
        }
        if self.palette.is_some() {
            if self.palette_key(key) {
                return;
            }
            if let Some(a) = self
                .keymap
                .resolve(&[Scope::Palette, Scope::Global], key.chord)
            {
                self.run(a);
            }
            return;
        }
        if self.magic_key(key) {
            return;
        }
        if self.terminal_has_keys() {
            self.hover = None;
            self.completion = None;
            return self.terminal_key(key);
        }
        if self.find_has_keys() && self.find_key(key) {
            return;
        }
        if self.search_has_keys() && self.search_key(key) {
            return;
        }
        if self.hover_key(key) {
            return;
        }
        if self.completion_key(key) {
            return;
        }
        let scopes: &[Scope] = match self.focus {
            Focus::Editor => &[Scope::Editor, Scope::Global],
            Focus::Explorer => &[Scope::Explorer, Scope::Global],
            Focus::Panel => &[Scope::Global],
        };
        if let Some(a) = self.keymap.resolve(scopes, key.chord) {
            if a != Action::LspComplete {
                self.completion = None;
            }
            self.run(a);
            return;
        }
        self.armed = None;
        match self.focus {
            Focus::Editor => self.editor_key(key),
            Focus::Explorer => self.explorer_key(key),
            Focus::Panel => self.panel_key(key),
        }
    }

    fn editor_key(&mut self, key: KeyInput) {
        match self.content_in(self.ws.focused()) {
            Some(TabContent::Agents) => return self.launcher_key(key),
            Some(TabContent::Git) => return self.git_key(key),
            Some(TabContent::Tunnels) => return self.tunnels_key(key),
            Some(TabContent::Docker) => return self.docker_key(key),
            // Ctrl+Enter is not bound: it is a plain Enter everywhere else.
            Some(TabContent::Databases)
                if key.chord.key == Key::Enter
                    && key.chord.mods.ctrl
                    && self.db.area == Area::Sql =>
            {
                return self.db_run();
            }
            Some(TabContent::Databases)
                if self.db.area != Area::Sql || key.chord.key == Key::Esc =>
            {
                return self.db_key(key);
            }
            _ => {}
        }
        if key.chord.key == Key::Esc && self.active_preview().is_none() {
            if let Some((_, tab, _)) = self.active_editor() {
                let head = self.views[&tab].sel.head;
                self.set_selection(tab, Selection::point(head));
            }
            self.close_find();
            return;
        }
        if let Some((pane, tab, _)) = self.active_preview() {
            let page = self.frame.pane(pane).map_or(20, |p| p.body.h as usize);
            self.preview_key(tab, key, page.saturating_sub(1));
            return;
        }
        let Some((pane, tab, doc)) = self.active_editor() else {
            return;
        };
        let page = (self.text_rect(pane).h as usize).saturating_sub(1);
        let sel = self.views.get(&tab).map(|v| v.sel).unwrap_or_default();
        if let Some(change) = self.pair_key(doc, sel, key) {
            if change.edits.is_empty() {
                self.set_selection(tab, change.selection);
            } else {
                self.apply_change(tab, doc, change, false);
            }
            self.after_editor_key(key.text);
            return;
        }
        let cfg = self.doc_cfg(doc);
        match editor::handle_key(&self.docs[&doc], sel, key, page, &cfg) {
            EditorKey::Moved(s) => {
                let s = self.skip_folded(tab, &self.docs[&doc], sel, s);
                self.set_selection(tab, s);
                self.after_editor_key(None);
            }
            EditorKey::Change { change, typing } => {
                self.apply_change(tab, doc, change, typing);
                self.after_editor_key(key.text);
            }
            EditorKey::Ignored => {}
        }
    }

    fn explorer_key(&mut self, key: KeyInput) {
        let height = self
            .frame
            .left_dock
            .map_or(10, |r| r.h.saturating_sub(1) as usize);
        let e = &mut self.explorer;
        match key.chord.key {
            Key::Up => e.move_selection(-1),
            Key::Down => e.move_selection(1),
            Key::PageUp => e.move_selection(-(height as isize)),
            Key::PageDown => e.move_selection(height as isize),
            Key::Home => e.selected = 0,
            Key::End => e.move_selection(isize::MAX / 2),
            Key::Right => {
                let i = e.selected;
                if e.rows.get(i).is_some_and(|n| n.is_dir) {
                    if e.rows[i].expanded {
                        e.move_selection(1);
                    } else {
                        e.expand(i);
                    }
                }
            }
            Key::Left => {
                let i = e.selected;
                if e.rows.get(i).is_some_and(|n| n.expanded) {
                    e.collapse(i);
                } else if let Some(p) = e.parent_of(i) {
                    e.selected = p;
                }
            }
            // What is left of holding the magic key and Space opens nothing.
            Key::Char(' ') if key.chord.mods.ctrl => {}
            Key::Enter | Key::Char(' ') => self.activate_explorer_row(self.explorer.selected),
            Key::Esc => self.focus = Focus::Editor,
            _ => {}
        }
        self.explorer.ensure_visible(height);
    }

    fn activate_explorer_row(&mut self, row: usize) {
        let Some(node) = self.explorer.rows.get(row).cloned() else {
            return;
        };
        self.explorer.selected = row;
        if node.is_dir {
            self.explorer.toggle(row);
        } else if let Err(e) = self.open_path(&node.path) {
            self.warn(e);
        }
    }

    /// Forgets the last click (tests: the next click counts as a first one).
    #[cfg(test)]
    pub(crate) fn last_click_reset(&mut self) {
        self.last_click = None;
    }

    pub(crate) fn click_count(&mut self, col: u16, row: u16) -> u8 {
        let now = Instant::now();
        let n = match self.last_click {
            Some((t, c, r, n)) if c == col && r == row && now.duration_since(t) < MULTI_CLICK => {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, col, row, n));
        n
    }

    fn handle_mouse(&mut self, m: MouseInput) {
        if self.settings_ui.is_some() {
            match m.kind {
                MouseKind::Down(Button::Left) => self.settings_click(m.col, m.row),
                MouseKind::ScrollUp => self.settings_scroll(-1),
                MouseKind::ScrollDown => self.settings_scroll(1),
                _ => {}
            }
            return;
        }
        if let Some(prompt) = &self.prompt {
            // A click elsewhere cancels.
            if matches!(m.kind, MouseKind::Down(_)) && !prompt.rect.contains(m.col, m.row) {
                self.prompt = None;
            }
            return;
        }
        match m.kind {
            MouseKind::Down(button) => {
                self.cycling = None;
                self.magic = None;
                self.mouse_down(m, button);
            }
            MouseKind::Drag(Button::Left) if self.tab_drag.is_some() => self.drag_tab(m.col, m.row),
            MouseKind::Drag(Button::Left) => self.mouse_drag(m),
            MouseKind::Up(_) => {
                if let Some(Drag::PreviewSelect { tab, .. }) = self.drag {
                    if let Some(doc) = self.preview_doc(tab) {
                        self.release_preview(tab, doc);
                    }
                }
                if let Some(Drag::TermSelect(pane)) = self.drag {
                    self.terminal_drag(pane, m.col, m.row, true);
                }
                self.drag = None;
                self.drop_tab();
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta: isize = if m.kind == MouseKind::ScrollUp { -1 } else { 1 };
                // Shift turns the wheel sideways, where that does something.
                if !m.mods.shift || !self.scroll_sideways(m.col, m.row, delta) {
                    self.scroll_at(m.col, m.row, delta);
                }
            }
            MouseKind::ScrollLeft => {
                self.scroll_sideways(m.col, m.row, -1);
            }
            MouseKind::ScrollRight => {
                self.scroll_sideways(m.col, m.row, 1);
            }
            MouseKind::Drag(_) => {}
        }
    }

    fn mouse_down(&mut self, m: MouseInput, button: Button) {
        if button == Button::Left && m.row == self.frame.status.y && self.status_click(m.col, m.row)
        {
            return;
        }
        if self.palette.is_none() && self.find_click(m.col, m.row) {
            return;
        }
        let Some(hit) = self.frame.hits.hit(m.col, m.row) else {
            return;
        };
        if !matches!(hit.target, HitTarget::TabClose { .. }) {
            self.armed = None;
        }
        if hit.target != HitTarget::Overlay {
            self.hover = None;
        }
        if !matches!(hit.target, HitTarget::Overlay | HitTarget::OverlayRow(_)) {
            self.completion = None;
        }
        if let HitTarget::EditorBody { pane } = hit.target {
            let text = self.press_sql(pane, m.col, m.row);
            if !text && self.content_in(pane).is_some_and(|c| c.doc().is_none()) {
                let b = match button {
                    Button::Left => clycody_term::MouseButton::Left,
                    Button::Middle => clycody_term::MouseButton::Middle,
                    Button::Right => clycody_term::MouseButton::Right,
                };
                let drags = self.tool_click(pane, m.col, m.row, b) && button == Button::Left;
                self.drag = drags.then_some(Drag::TermSelect(pane));
                return;
            }
        }
        match (hit.target, button) {
            (HitTarget::Backdrop, _) => self.close_palette(),
            (HitTarget::OverlayRow(i), Button::Left) if self.palette.is_some() => {
                self.execute_palette(i)
            }
            (HitTarget::OverlayRow(i), Button::Left) => self.accept_completion(i),
            (HitTarget::QuickAction(i), Button::Left) => self.quick_run(i),
            (HitTarget::Overlay | HitTarget::QuickAction(_), _) => {}
            (HitTarget::Tab { pane, tab }, Button::Middle)
            | (HitTarget::TabClose { pane, tab }, Button::Left) => self.close_tab(pane, tab),
            (HitTarget::Tab { pane, tab }, Button::Left) => {
                self.ws.activate(pane, tab);
                self.focus = Focus::Editor;
                self.press_tab(pane, tab, m.col, m.row);
            }
            (HitTarget::TabScroll { pane, right }, Button::Left) => {
                self.ws.scroll_tabs(pane, if right { 1 } else { -1 });
            }
            (HitTarget::TabBar { pane }, _) => {
                self.ws.focus(pane);
                self.focus = Focus::Editor;
            }
            (HitTarget::Divider { node }, Button::Left) => {
                if let Some(d) = self.frame.dividers.iter().find(|d| d.node == node) {
                    self.drag = Some(Drag::Divider(*d));
                }
            }
            (HitTarget::DockHandle(side), Button::Left) => self.drag = Some(Drag::Dock(side)),
            (HitTarget::DockBody(DockSide::Left), Button::Left) => {
                self.focus = Focus::Explorer;
                // Row 0 is the header; opening a file moves focus to the editor.
                if let Some(dock) = self.frame.left_dock.filter(|d| m.row > d.y) {
                    let row = self.explorer.scroll + (m.row - dock.y - 1) as usize;
                    self.activate_explorer_row(row);
                }
            }
            (HitTarget::DockBody(DockSide::Bottom), Button::Left) => {
                // Row 0 is the header.
                if let Some(dock) = self.frame.bottom_dock.filter(|d| m.row > d.y) {
                    self.open_panel_row(self.panel.scroll + (m.row - dock.y - 1) as usize);
                }
            }
            (HitTarget::DockTab(_, i), Button::Left) => {
                if let Some(panel) = self.panel.tabs.get(i).map(|t| t.0) {
                    self.show_panel(panel);
                }
            }
            (HitTarget::Slider(i), Button::Left) => {
                self.drag = self.press_bar(i, m.col, m.row).map(Drag::Bar);
            }
            (HitTarget::EditorBody { pane }, Button::Left) => {
                self.ws.focus(pane);
                self.focus = Focus::Editor;
                if let Some((_, tab, _)) = self.active_preview() {
                    let body = self.frame.pane(pane).map_or_else(Rect::default, |p| p.body);
                    let col = m.col.saturating_sub(body.x + 1) as usize;
                    let row = m.row.saturating_sub(body.y) as usize;
                    let clicks = self.click_count(m.col, m.row);
                    self.press_preview(tab, col, row, clicks);
                    self.drag = Some(Drag::PreviewSelect { pane, tab });
                    return;
                }
                let Some((_, tab, doc)) = self.active_editor() else {
                    return;
                };
                let Some(pos) = self.pos_at(pane, tab, doc, m.col, m.row) else {
                    return;
                };
                // The gutter's fold marker column.
                let body_x = self.text_rect(pane).x;
                let marker = body_x + editor::gutter_width(self.docs[&doc].len_lines()) - 2;
                if m.col == marker {
                    let line = self.docs[&doc].char_to_line_col(pos).0;
                    if self.toggle_fold_at(tab, line) {
                        return;
                    }
                }
                let clicks = self.click_count(m.col, m.row);
                let buf = &self.docs[&doc];
                let old = self.views[&tab].sel;
                let sel = match clicks {
                    2 => Selection::word_at(buf, pos),
                    3 => Selection::line_at(buf, pos),
                    _ if m.mods.shift => Selection::new(old.anchor, pos),
                    _ => Selection::point(pos),
                };
                if let Some(v) = self.views.get_mut(&tab) {
                    v.sel = sel;
                }
                if m.mods.ctrl {
                    self.run(Action::LspGotoDef);
                } else {
                    self.drag = Some(Drag::Select { pane, tab });
                }
            }
            _ => {}
        }
    }

    fn mouse_drag(&mut self, m: MouseInput) {
        match self.drag {
            Some(Drag::Divider(d)) => {
                self.ws.tree.set_ratio(d.node, ratio_at(&d, m.col, m.row));
            }
            Some(Drag::Dock(DockSide::Left)) => {
                self.ws.left.size =
                    frame::clamp_dock(m.col + 1, self.frame.area.w, self.layout_cfg.min_pane_width);
            }
            Some(Drag::Dock(DockSide::Bottom)) => {
                let main_h = self.frame.area.h.saturating_sub(1);
                self.ws.bottom.size = frame::clamp_dock(
                    main_h.saturating_sub(m.row),
                    main_h,
                    self.layout_cfg.min_pane_height,
                );
            }
            Some(Drag::TermSelect(pane)) => self.terminal_drag(pane, m.col, m.row, false),
            Some(Drag::Bar(bar)) => {
                self.drag = Some(Drag::Bar(self.drag_bar(bar, m.col, m.row)));
            }
            Some(Drag::PreviewSelect { pane, tab }) => {
                let Some(body) = self.frame.pane(pane).map(|p| p.body) else {
                    return;
                };
                let col = m.col.saturating_sub(body.x + 1) as usize;
                let row = m.row as isize - body.y as isize;
                self.drag_preview(tab, col, row, body.h as usize);
            }
            Some(Drag::Select { pane, tab }) => {
                let Some(doc) = self.doc_of(tab) else { return };
                let body = self.text_rect(pane);
                // Dragging past the edges scrolls.
                if m.row < body.y {
                    self.scroll_view(tab, doc, -1);
                } else if m.row >= body.bottom() {
                    self.scroll_view(tab, doc, 1);
                }
                let row = m.row.clamp(body.y, body.bottom().saturating_sub(1));
                if let Some(pos) = self.pos_at(pane, tab, doc, m.col, row) {
                    if let Some(v) = self.views.get_mut(&tab) {
                        v.sel.head = pos;
                        v.sel.goal_col = None;
                    }
                }
            }
            None => {}
        }
    }

    fn scroll_at(&mut self, col: u16, row: u16, delta: isize) {
        let Some(hit) = self.frame.hits.hit(col, row) else {
            return;
        };
        if self.wheel_tabs(hit.target, delta) {
            return;
        }
        let n = self.cfg.scroll_lines as isize * delta;
        match hit.target {
            HitTarget::OverlayRow(_) | HitTarget::QuickAction(_) | HitTarget::Overlay => {
                if self.palette.is_some() {
                    self.palette_move(delta);
                } else if self.completion.is_some() {
                    self.scroll_completion(delta);
                } else if let Some(h) = self.hover.as_mut() {
                    h.scroll_by(n);
                }
            }
            HitTarget::EditorBody { pane } if self.content_in(pane) == Some(TabContent::Git) => {
                self.git_wheel(pane, col, row, n);
            }
            HitTarget::EditorBody { pane }
                if self.content_in(pane) == Some(TabContent::Databases) =>
            {
                self.db_wheel(pane, col, row, n);
            }
            HitTarget::EditorBody { pane } if self.content_in(pane) == Some(TabContent::Docker) => {
                self.docker.pos.wheel(n);
            }
            HitTarget::EditorBody { pane }
                if self.content_in(pane) == Some(TabContent::Tunnels) =>
            {
                self.tunnels.pos.wheel(n);
            }
            HitTarget::EditorBody { pane } if self.content_in(pane) == Some(TabContent::Search) => {
                self.search_wheel(n);
            }
            HitTarget::EditorBody { pane } if self.session_in(pane).is_some() => {
                self.terminal_wheel(pane, col, row, delta < 0);
            }
            HitTarget::DockBody(DockSide::Bottom) | HitTarget::DockTab(..) => {
                self.scroll_panel(n);
            }
            HitTarget::Slider(i) => self.wheel_bar(i, n),
            HitTarget::EditorBody { pane } | HitTarget::TabBar { pane } => {
                let Some(tab) = self
                    .ws
                    .pane(pane)
                    .and_then(|p| p.active_tab())
                    .map(|t| t.id)
                else {
                    return;
                };
                if self.preview_doc(tab).is_some() {
                    self.scroll_preview(tab, n);
                    return;
                }
                let Some(doc) = self.doc_of(tab) else { return };
                self.scroll_view(tab, doc, n);
                if let Some(v) = self.views.get_mut(&tab) {
                    v.reveal = false;
                }
            }
            HitTarget::DockBody(DockSide::Left) => {
                let rows = self.explorer.rows.len();
                self.explorer.scroll = self
                    .explorer
                    .scroll
                    .saturating_add_signed(n)
                    .min(rows.saturating_sub(1));
            }
            _ => {}
        }
    }

    /// Scrolls what is at `(col, row)` sideways. Returns whether it can.
    fn scroll_sideways(&mut self, col: u16, row: u16, delta: isize) -> bool {
        let n = self.cfg.scroll_lines as isize * delta * 2;
        match self.frame.hits.hit(col, row).map(|h| h.target) {
            Some(HitTarget::EditorBody { pane }) => self.wheel_sideways(pane, n),
            Some(target) => self.wheel_tabs(target, delta),
            None => false,
        }
    }

    /// The wheel over a tab strip whose tabs do not fit. Returns whether it
    /// was over one.
    fn wheel_tabs(&mut self, target: HitTarget, delta: isize) -> bool {
        let pane = match target {
            HitTarget::Tab { pane, .. }
            | HitTarget::TabClose { pane, .. }
            | HitTarget::TabScroll { pane, .. }
            | HitTarget::TabBar { pane } => pane,
            _ => return false,
        };
        let scrolls = self.frame.pane(pane).is_some_and(|p| !p.arrows.is_empty());
        if scrolls {
            self.ws.scroll_tabs(pane, delta);
        }
        scrolls
    }

    /// Document line shown `row` rows below `first` (the last line if past the end).
    pub(crate) fn line_at_row(
        &self,
        tab: TabId,
        buf: &DocumentBuffer,
        first: usize,
        row: usize,
    ) -> usize {
        let total = buf.len_lines();
        match self.folds(tab) {
            Some(f) => f.step(first, row as isize, total),
            None => (first + row).min(total - 1),
        }
    }

    /// Scrolls `tab` by `n` visible lines.
    pub(crate) fn scroll_view(&mut self, tab: TabId, doc: DocId, n: isize) {
        let total = self.docs[&doc].len_lines();
        let Some(v) = self.views.get(&tab).copied() else {
            return;
        };
        let line = match self.folds(tab) {
            Some(f) => f.step(v.scroll_line, n, total),
            None => v
                .scroll_line
                .saturating_add_signed(n)
                .min(total.saturating_sub(1)),
        };
        if let Some(v) = self.views.get_mut(&tab) {
            v.scroll_line = line;
        }
    }

    /// Document position under the cell `(col, row)` of `pane`'s body.
    fn pos_at(&self, pane: PaneId, tab: TabId, doc: DocId, col: u16, row: u16) -> Option<usize> {
        let body = self.text_rect(pane);
        let buf = self.docs.get(&doc)?;
        let view = self.views.get(&tab)?;
        let gutter = editor::gutter_width(buf.len_lines());
        let line = self.line_at_row(
            tab,
            buf,
            view.scroll_line,
            row.saturating_sub(body.y) as usize,
        );
        let text = buf.line_text(line);
        let x0 = body.x + gutter;
        let dcol = view.scroll_col + col.saturating_sub(x0) as usize;
        let c = editor::col_at_display(&text, dcol, self.cfg.tab_width);
        Some(buf.line_col_to_char(line, c))
    }

    // ----- frame preparation ----------------------------------------------

    /// Lays out the frame for `area`: recomputes rectangles and hit targets,
    /// scrolls views to their cursors and positions the palette.
    pub fn prepare(&mut self, area: Rect) {
        self.ws.sync_zoom();
        self.frame = frame::compute(&self.ws, area, self.layout_cfg, |t| {
            self.tab_info(t.content)
        });
        for pl in &self.frame.panes {
            self.ws.set_strip(pl.pane, pl.strip);
        }
        if self
            .ws
            .active_tab()
            .is_some_and(|t| t.content.doc().is_some())
        {
            self.doc_pane = Some(self.ws.focused());
        }
        self.prepare_magic();
        self.prepare_find();
        self.reserve_bars();
        for pl in self.frame.panes.clone() {
            let Some(tab) = self
                .ws
                .pane(pl.pane)
                .and_then(|p| p.active_tab())
                .map(|t| t.id)
            else {
                continue;
            };
            let Some(doc) = self.doc_of(tab) else {
                continue;
            };
            let body = self.text_rect(pl.pane);
            self.sync_syntax(doc);
            let buf = &self.docs[&doc];
            {
                let view = self.views.entry(tab).or_default();
                view.sel = view.sel.clamp(buf);
            }
            self.sync_folds(tab, doc);
            self.sync_structure(doc);
            let buf = &self.docs[&doc];
            let empty = FoldState::default();
            let folds = self.folds.get(&tab).map_or(&empty, |f| &f.state);
            let view = self.views.entry(tab).or_default();
            let total = buf.len_lines();
            view.scroll_line = folds.next_visible(view.scroll_line.min(total.saturating_sub(1)));
            if view.scroll_line >= total {
                view.scroll_line = folds.prev_visible(total).unwrap_or(0);
            }
            if view.reveal {
                let gutter = editor::gutter_width(buf.len_lines());
                let w = body.w.saturating_sub(gutter) as usize;
                editor::reveal(view, buf, w, body.h as usize, &self.cfg, folds);
                view.reveal = false;
            }
        }
        if let Some(dock) = self.frame.left_dock {
            self.explorer.follow(dock.h.saturating_sub(1) as usize);
        }
        let bodies: Vec<(PaneId, Rect)> =
            self.frame.panes.iter().map(|p| (p.pane, p.body)).collect();
        self.prepare_previews(&bodies);
        self.prepare_panel();
        self.prepare_terminals();
        self.prepare_git();
        self.prepare_search();
        self.prepare_tunnels();
        self.prepare_docker();
        self.prepare_databases();
        self.prepare_bars();
        self.prepare_hover(area);
        self.prepare_completion(area);
        if let Some(p) = self.prompt.as_mut() {
            p.place(area);
        }
        let center = self.in_center();
        if let Some(p) = self.palette.as_mut() {
            let w = area.w.saturating_sub(4).clamp(20.min(area.w), 90);
            let max_rows = (area.h.saturating_sub(5) as usize).min(PALETTE_ROWS);
            let mut visible = p.items.len().clamp(1, max_rows.max(1));
            let mut rect = Rect::new(
                area.x + (area.w - w) / 2,
                area.y + 1.min(area.h),
                w,
                (visible as u16 + 3).min(area.h),
            );
            if center {
                rect = Self::center_rect(area);
                visible = rect.h.saturating_sub(3).max(1) as usize;
            }
            p.rect = rect;
            p.visible = visible;
            // Below the query, inside the border.
            let rows = Rect::new(
                rect.x + 1,
                rect.y + 2,
                rect.w.saturating_sub(2),
                rect.h.saturating_sub(3),
            );
            let (list, bar) = if center {
                crate::quick::split(rows)
            } else {
                (rows, Rect::default())
            };
            p.bar = bar;
            if p.quick
                .is_some_and(|i| crate::quick::buttons(bar).count() <= i)
            {
                p.quick = None;
            }
            p.palette.ensure_visible(visible);
            self.frame.hits.push(area, 9, HitTarget::Backdrop);
            self.frame.hits.push(rect, 10, HitTarget::Overlay);
            for r in 0..visible {
                let idx = p.palette.scroll + r;
                if idx < p.items.len() {
                    let row = Rect::new(list.x, list.y + r as u16, list.w, 1);
                    self.frame.hits.push(row, 11, HitTarget::OverlayRow(idx));
                }
            }
            for (i, button) in crate::quick::buttons(bar) {
                self.frame.hits.push(button, 11, HitTarget::QuickAction(i));
            }
        }
    }
}

/// Line-count change of each edit, applied one after another to `before`.
fn line_shifts(before: &ropey::Rope, edits: &[Edit]) -> Vec<LineShift> {
    let mut rope = before.clone();
    edits
        .iter()
        .map(|e| {
            let end = e.range.end.min(rope.len_chars());
            let start = e.range.start.min(end);
            let line = rope.char_to_line(start);
            let at_line_start = rope.line_to_char(line) == start;
            let removed = rope.char_to_line(end) - line;
            let added = e.text.matches('\n').count();
            rope.remove(start..end);
            rope.insert(start, &e.text);
            LineShift {
                at_line_start,
                line,
                removed,
                added,
            }
        })
        .collect()
}

fn lsp_version(buf: &DocumentBuffer) -> i32 {
    i32::try_from(buf.version().0).unwrap_or(i32::MAX)
}

/// Whether `id` is a language's main server rather than a linter.
fn is_server(id: &str) -> bool {
    clycody_lsp::server_info(id).is_some()
}

fn count_severities<'a>(diags: impl Iterator<Item = &'a Diag>) -> (usize, usize) {
    diags.fold((0, 0), |(errors, warnings), d| match d.severity {
        Severity::Error => (errors + 1, warnings),
        Severity::Warning => (errors, warnings + 1),
        _ => (errors, warnings),
    })
}

fn info_item(text: &str) -> PaletteItem {
    PaletteItem {
        label: text.into(),
        detail: String::new(),
        positions: Vec::new(),
        action: PaletteAction::None,
    }
}

/// Maps a position in another view through `e`.
fn shift(pos: usize, e: &Edit) -> usize {
    let inserted = e.text.chars().count();
    if pos <= e.range.start {
        pos
    } else if pos >= e.range.end {
        pos - e.range.len() + inserted
    } else {
        e.range.start + inserted
    }
}
