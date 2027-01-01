//! Chords, binding scopes, actions and keymap presets.
//!
//! Every key chord, palette command and (later) menu entry resolves to one
//! canonical [`Action`]. Editing primitives (typing, arrows, Backspace…) are
//! handled by the editor input handler, not by bindings.

use std::fmt;

/// Modifier set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt / Option.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
}

impl Mods {
    /// No modifiers.
    pub const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };
    /// Control only.
    pub const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
    };
}

/// Normalized key, independent of the terminal backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// Printable char (letters stored lowercase in chords).
    Char(char),
    /// Function key F1..F24.
    F(u8),
    /// Enter.
    Enter,
    /// Escape.
    Esc,
    /// Tab.
    Tab,
    /// Shift+Tab.
    BackTab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
}

/// Modifiers + key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    /// Modifiers.
    pub mods: Mods,
    /// Key.
    pub key: Key,
}

impl Chord {
    /// Builds a normalized chord: uppercase letters become lowercase + Shift,
    /// and Shift is dropped from non-letter chars (it is already in the char).
    pub fn new(mut mods: Mods, key: Key) -> Self {
        let key = match key {
            Key::Char(c) if c.is_alphabetic() => {
                if c.is_uppercase() {
                    mods.shift = true;
                }
                Key::Char(c.to_lowercase().next().unwrap_or(c))
            }
            Key::Char(c) => {
                mods.shift = false;
                Key::Char(c)
            }
            other => other,
        };
        Self { mods, key }
    }

    /// Parses `"ctrl+shift+p"`, `"alt+left"`, `"f1"`, `"ctrl+\\"`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut mods = Mods::NONE;
        let parts: Vec<&str> = s.split('+').collect();
        // A trailing "+" means the key itself is '+'.
        let (mod_parts, key_part) = if s.ends_with("++") || s == "+" {
            (&parts[..parts.len().saturating_sub(2)], "+")
        } else {
            (&parts[..parts.len() - 1], parts[parts.len() - 1])
        };
        for m in mod_parts {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" | "option" | "meta" => mods.alt = true,
                "shift" => mods.shift = true,
                other => return Err(format!("unknown modifier `{other}` in `{s}`")),
            }
        }
        let lower = key_part.to_ascii_lowercase();
        let key = match lower.as_str() {
            "enter" | "return" => Key::Enter,
            "esc" | "escape" => Key::Esc,
            "tab" => Key::Tab,
            "backtab" => Key::BackTab,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "insert" | "ins" => Key::Insert,
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" | "pgup" => Key::PageUp,
            "pagedown" | "pgdn" => Key::PageDown,
            "space" => Key::Char(' '),
            f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u8>().is_ok() => {
                Key::F(f[1..].parse().unwrap_or(1))
            }
            _ => {
                let mut chars = key_part.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::Char(c),
                    _ => return Err(format!("unknown key `{key_part}` in `{s}`")),
                }
            }
        };
        Ok(Self::new(mods, key))
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.mods.alt {
            f.write_str("Alt+")?;
        }
        if self.mods.shift {
            f.write_str("Shift+")?;
        }
        match self.key {
            Key::Char(' ') => f.write_str("Space"),
            Key::Char(c) => write!(f, "{}", c.to_uppercase()),
            Key::F(n) => write!(f, "F{n}"),
            other => write!(f, "{other:?}"),
        }
    }
}

/// Where a binding applies. Resolution walks scopes innermost-first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Everywhere.
    Global,
    /// Text editor has focus.
    Editor,
    /// File explorer has focus.
    Explorer,
    /// Command palette is open.
    Palette,
}

impl Scope {
    /// Every scope.
    pub const ALL: &'static [Scope] = &[
        Scope::Global,
        Scope::Editor,
        Scope::Explorer,
        Scope::Palette,
    ];

    /// Stable ID (used in config files).
    pub fn id(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Editor => "editor",
            Scope::Explorer => "explorer",
            Scope::Palette => "palette",
        }
    }

    /// Looks up a scope by ID.
    pub fn from_id(id: &str) -> Option<Scope> {
        Self::ALL.iter().copied().find(|s| s.id() == id)
    }
}

macro_rules! actions {
    ($($variant:ident => $id:literal, $title:literal;)*) => {
        /// Canonical action IDs.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action {
            $(
                #[doc = $title]
                $variant,
            )*
        }

        impl Action {
            /// Every action, in palette order.
            pub const ALL: &'static [Action] = &[$(Action::$variant),*];

            /// Stable dotted ID (used in config files).
            pub fn id(self) -> &'static str {
                match self { $(Action::$variant => $id),* }
            }

            /// Human title (palette).
            pub fn title(self) -> &'static str {
                match self { $(Action::$variant => $title),* }
            }

            /// Looks up an action by ID.
            pub fn from_id(id: &str) -> Option<Action> {
                match id { $($id => Some(Action::$variant),)* _ => None }
            }
        }
    };
}

actions! {
    PaletteFiles => "palette.open_files", "Go to File…";
    PaletteCommands => "palette.open_commands", "Show All Commands";
    CommandCenter => "palette.everything", "Command Center";
    PaletteGotoLine => "palette.goto_line", "Go to Line…";
    FileSave => "file.save", "File: Save";
    FileSaveAll => "file.save_all", "File: Save All";
    FileNew => "file.new", "File: New File…";
    FolderNew => "file.new_folder", "File: New Folder…";
    FileRename => "file.rename", "File: Rename or Move…";
    FileDelete => "file.delete", "File: Move to Trash…";
    AppQuit => "app.quit", "Quit clycody";
    DockToggleLeft => "dock.toggle_left", "View: Toggle Explorer";
    DockToggleBottom => "dock.toggle_bottom", "View: Toggle Bottom Panel";
    MinimapToggle => "view.toggle_minimap", "View: Toggle Minimap";
    FocusExplorer => "focus.explorer", "View: Focus Explorer";
    FocusEditor => "focus.editor", "View: Focus Editor";
    SplitVertical => "split.vertical", "Split Editor Right";
    SplitHorizontal => "split.horizontal", "Split Editor Down";
    FocusNext => "focus.next", "Focus Next Window";
    FocusLeft => "focus.left", "Focus Pane Left";
    FocusRight => "focus.right", "Focus Pane Right";
    FocusUp => "focus.up", "Focus Pane Above";
    FocusDown => "focus.down", "Focus Pane Below";
    TabClose => "tab.close", "Close Tab";
    TabNext => "tab.next", "Next Tab";
    TabPrev => "tab.prev", "Previous Tab";
    EditUndo => "edit.undo", "Undo";
    EditRedo => "edit.redo", "Redo";
    EditCopy => "edit.copy", "Copy";
    EditCut => "edit.cut", "Cut";
    EditPaste => "edit.paste", "Paste";
    EditSelectAll => "edit.select_all", "Select All";
    EditDeleteLine => "edit.delete_line", "Delete Line";
    FindOpen => "find.open", "Find in File";
    FindReplace => "find.replace", "Replace in File";
    FindNext => "find.next", "Find Next";
    FindPrev => "find.prev", "Find Previous";
    SearchWorkspace => "search.workspace", "Search in Workspace…";
    ProblemNext => "problem.next", "Go to Next Problem";
    ProblemPrev => "problem.prev", "Go to Previous Problem";
    PanelProblems => "panel.problems", "View: Show Problems";
    PanelPlaces => "panel.places", "View: Show References";
    LspGotoDef => "lsp.goto_def", "Go to Definition";
    LspRefs => "lsp.refs", "Find All References";
    LspHover => "lsp.hover", "Show Type and Documentation";
    LspComplete => "lsp.complete", "Trigger Suggestions";
    EditFormat => "edit.format", "Format Document";
    BracketMatch => "edit.match_bracket", "Go to Matching Bracket";
    FoldToggle => "fold.toggle", "Fold / Unfold";
    FoldAll => "fold.all", "Fold All";
    UnfoldAll => "fold.unfold_all", "Unfold All";
    MagicKey => "magic.open", "Magic Key: Move Tab…";
    TabReload => "tab.reload", "Reload Tab";
    TabSwap => "tab.swap", "Swap Two Tabs…";
    GroupResize => "layout.resize", "Resize Group with the Arrows…";
    ZoomToggle => "view.zoom", "View: Toggle Full Screen Tab";
    TabMoveLeft => "tab.move_left", "Move Tab to the Group on the Left";
    TabMoveRight => "tab.move_right", "Move Tab to the Group on the Right";
    TabMoveUp => "tab.move_up", "Move Tab to the Group Above";
    TabMoveDown => "tab.move_down", "Move Tab to the Group Below";
    TabMovePrev => "tab.move_prev", "Move Tab Left in Its Group";
    TabMoveNext => "tab.move_next", "Move Tab Right in Its Group";
    ResizeLeft => "layout.resize_left", "Move Border Left";
    ResizeRight => "layout.resize_right", "Move Border Right";
    ResizeUp => "layout.resize_up", "Move Border Up";
    ResizeDown => "layout.resize_down", "Move Border Down";
    LayoutEqualize => "layout.equalize", "Equalize Split Sizes";
    TerminalToggle => "terminal.toggle", "View: Toggle Terminal";
    TerminalNew => "terminal.new", "Terminal: New Terminal";
    AgentsToggle => "agents.toggle", "View: Toggle Agents";
    AgentsFocus => "agents.focus", "Agents: Go to Agents";
    AgentNew => "agents.new", "Agents: New Agent…";
    TunnelsToggle => "tunnels.toggle", "View: Toggle Tunnels";
    DatabasesRun => "databases.run", "Databases: Run SQL";
    DatabasesToggle => "databases.toggle", "View: Toggle Databases";
    DockerToggle => "docker.toggle", "View: Toggle Docker";
    GitToggle => "git.toggle", "View: Toggle Git";
    GitCommit => "git.commit", "Git: Commit…";
    TerminalCopy => "terminal.copy", "Terminal: Copy Selection";
    TerminalPaste => "terminal.paste", "Terminal: Paste";
    ThemeSelect => "theme.select", "Preferences: Color Theme";
    ThemeNew => "theme.new", "Preferences: New Color Theme from Current";
    ThemesReload => "theme.reload", "Preferences: Reload Themes";
    SettingsOpen => "settings.open", "Preferences: Open Settings";
    SettingsShortcuts => "settings.shortcuts", "Preferences: Keyboard Shortcuts";
    SettingsUserFile => "settings.user_file", "Preferences: Open User Settings File (TOML)";
    SettingsWorkspaceFile => "settings.workspace_file", "Preferences: Open Workspace Settings File (TOML)";
    MarkdownPreviewSide => "markdown.preview_side", "Markdown: Open Preview to the Side";
    MarkdownPreview => "markdown.preview", "Markdown: Toggle Preview";
    NavBack => "nav.back", "Go Back";
}

/// One binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// Scope.
    pub scope: Scope,
    /// Chord.
    pub chord: Chord,
    /// Action.
    pub action: Action,
}

/// A set of bindings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Keymap {
    /// The default VS Code-like preset.
    pub fn cua() -> Self {
        use Action::*;
        let g = Scope::Global;
        let e = Scope::Editor;
        let x = Scope::Explorer;
        let table: &[(Scope, &str, Action)] = &[
            (g, "ctrl+p", PaletteFiles),
            (g, "ctrl+shift+p", PaletteCommands),
            (g, "f1", PaletteCommands),
            (g, "ctrl+g", PaletteGotoLine),
            (g, "ctrl+s", FileSave),
            (g, "ctrl+alt+s", FileSaveAll),
            (g, "ctrl+n", FileNew),
            (g, "f2", FileRename),
            (x, "n", FileNew),
            (x, "shift+n", FolderNew),
            (x, "delete", FileDelete),
            (g, "ctrl+q", AppQuit),
            (g, "ctrl+b", DockToggleLeft),
            (g, "ctrl+j", DockToggleBottom),
            (g, "ctrl+t", MagicKey),
            (g, "ctrl+shift+e", FocusExplorer),
            (g, "ctrl+\\", SplitVertical),
            (g, "alt+shift+d", SplitVertical),
            (g, "alt+shift+h", SplitHorizontal),
            (g, "alt+left", FocusLeft),
            (g, "alt+right", FocusRight),
            (g, "alt+up", FocusUp),
            (g, "alt+down", FocusDown),
            (g, "ctrl+w", TabClose),
            // `Ctrl+W` belongs to the program in a terminal tab.
            (g, "alt+shift+w", TabClose),
            (g, "ctrl+pagedown", TabNext),
            (g, "ctrl+pageup", TabPrev),
            (g, "alt+.", TabNext),
            (g, "alt+,", TabPrev),
            (e, "ctrl+z", EditUndo),
            (e, "ctrl+shift+z", EditRedo),
            (e, "ctrl+y", EditRedo),
            (e, "ctrl+c", EditCopy),
            (e, "ctrl+x", EditCut),
            (e, "ctrl+v", EditPaste),
            (e, "ctrl+a", EditSelectAll),
            (g, "alt+m", MinimapToggle),
            (g, "ctrl+f", FindOpen),
            (g, "ctrl+h", FindReplace),
            (g, "f3", FindNext),
            (g, "shift+f3", FindPrev),
            (g, "ctrl+shift+f", SearchWorkspace),
            (g, "alt+f", SearchWorkspace),
            (g, "f8", ProblemNext),
            (g, "shift+f8", ProblemPrev),
            (g, "ctrl+shift+m", PanelProblems),
            (e, "f12", LspGotoDef),
            (e, "shift+f12", LspRefs),
            (e, "alt+i", LspHover),
            (e, "ctrl+space", LspComplete),
            (e, "ctrl+shift+i", EditFormat),
            (e, "alt+shift+i", EditFormat),
            (e, "alt+b", BracketMatch),
            (e, "alt+z", FoldToggle),
            (e, "ctrl+shift+[", FoldToggle),
            (e, "alt+shift+f", FoldAll),
            (e, "alt+shift+u", UnfoldAll),
            (g, "alt+v", MarkdownPreviewSide),
            (g, "ctrl+,", SettingsOpen),
            (g, "ctrl+`", TerminalToggle),
            (g, "alt+t", TerminalToggle),
            (g, "ctrl+shift+`", TerminalNew),
            (g, "alt+shift+t", TerminalNew),
            (g, "alt+a", AgentsToggle),
            (g, "alt+shift+a", AgentNew),
            (g, "alt+g", GitToggle),
            (g, "alt+u", TunnelsToggle),
            (g, "alt+d", DockerToggle),
            (g, "alt+s", DatabasesToggle),
            (g, "f5", DatabasesRun),
            (g, "ctrl+shift+c", TerminalCopy),
            (g, "ctrl+shift+v", TerminalPaste),
            (g, "f10", SettingsOpen),
            (g, "ctrl+alt+left", TabMoveLeft),
            (g, "ctrl+alt+right", TabMoveRight),
            (g, "ctrl+alt+up", TabMoveUp),
            (g, "ctrl+alt+down", TabMoveDown),
            (g, "ctrl+shift+pageup", TabMovePrev),
            (g, "ctrl+shift+pagedown", TabMoveNext),
            (g, "alt+shift+left", ResizeLeft),
            (g, "alt+shift+right", ResizeRight),
            (g, "alt+shift+up", ResizeUp),
            (g, "alt+shift+down", ResizeDown),
            (g, "alt+shift+v", MarkdownPreview),
            (g, "alt+-", NavBack),
            (e, "ctrl+shift+k", EditDeleteLine),
            (x, "ctrl+e", FocusEditor),
        ];
        let bindings = table
            .iter()
            .map(|(scope, c, action)| Binding {
                scope: *scope,
                chord: Chord::parse(c).expect("built-in chord parses"),
                action: *action,
            })
            .collect();
        Self { bindings }
    }

    /// Adds or replaces the binding for `(scope, chord)`.
    pub fn bind(&mut self, scope: Scope, chord: Chord, action: Action) {
        self.bindings
            .retain(|b| !(b.scope == scope && b.chord == chord));
        self.bindings.push(Binding {
            scope,
            chord,
            action,
        });
    }

    /// Removes every binding for `(scope, chord)`.
    pub fn unbind(&mut self, scope: Scope, chord: Chord) {
        self.bindings
            .retain(|b| !(b.scope == scope && b.chord == chord));
    }

    /// Action for `chord`, trying `scopes` in order.
    pub fn resolve(&self, scopes: &[Scope], chord: Chord) -> Option<Action> {
        scopes.iter().find_map(|s| {
            self.bindings
                .iter()
                .rev()
                .find(|b| b.scope == *s && b.chord == chord)
                .map(|b| b.action)
        })
    }

    /// Chords bound to `action` (for palette hints).
    pub fn chords_for(&self, action: Action) -> Vec<Chord> {
        self.bindings
            .iter()
            .filter(|b| b.action == action)
            .map(|b| b.chord)
            .collect()
    }

    /// All bindings.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display() {
        let c = Chord::parse("ctrl+shift+p").unwrap();
        assert_eq!(
            c,
            Chord::new(
                Mods {
                    ctrl: true,
                    shift: true,
                    alt: false
                },
                Key::Char('p')
            )
        );
        assert_eq!(c.to_string(), "Ctrl+Shift+P");
        assert_eq!(Chord::parse("Alt+Left").unwrap().to_string(), "Alt+Left");
        assert_eq!(Chord::parse("f12").unwrap().key, Key::F(12));
        assert_eq!(Chord::parse("ctrl+\\").unwrap().key, Key::Char('\\'));
        assert_eq!(Chord::parse("ctrl++").unwrap().key, Key::Char('+'));
        assert_eq!(Chord::parse("space").unwrap().to_string(), "Space");
        for (s, k) in [
            ("enter", Key::Enter),
            ("esc", Key::Esc),
            ("tab", Key::Tab),
            ("backtab", Key::BackTab),
            ("backspace", Key::Backspace),
            ("del", Key::Delete),
            ("ins", Key::Insert),
            ("right", Key::Right),
            ("up", Key::Up),
            ("down", Key::Down),
            ("home", Key::Home),
            ("end", Key::End),
            ("pgup", Key::PageUp),
            ("pgdn", Key::PageDown),
        ] {
            assert_eq!(Chord::parse(s).unwrap().key, k);
        }
        assert!(Chord::parse("hyper+x").is_err());
        assert!(Chord::parse("ctrl+banana").is_err());
    }

    #[test]
    fn normalization() {
        assert_eq!(
            Chord::new(Mods::CTRL, Key::Char('P')),
            Chord::parse("ctrl+shift+p").unwrap()
        );
        let shifted_punct = Chord::new(
            Mods {
                shift: true,
                ..Mods::CTRL
            },
            Key::Char('\\'),
        );
        assert_eq!(shifted_punct, Chord::parse("ctrl+\\").unwrap());
    }

    #[test]
    fn resolve_by_scope_and_override() {
        let mut km = Keymap::cua();
        let z = Chord::parse("ctrl+z").unwrap();
        assert_eq!(
            km.resolve(&[Scope::Editor, Scope::Global], z),
            Some(Action::EditUndo)
        );
        assert_eq!(km.resolve(&[Scope::Explorer, Scope::Global], z), None);
        assert_eq!(
            km.resolve(&[Scope::Global], Chord::parse("ctrl+p").unwrap()),
            Some(Action::PaletteFiles)
        );
        km.bind(
            Scope::Global,
            Chord::parse("ctrl+p").unwrap(),
            Action::PaletteCommands,
        );
        assert_eq!(
            km.resolve(&[Scope::Global], Chord::parse("ctrl+p").unwrap()),
            Some(Action::PaletteCommands)
        );
        assert_eq!(km.chords_for(Action::SplitVertical).len(), 2);
        assert!(km.bindings().len() > 20);
    }

    #[test]
    fn action_ids_roundtrip() {
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(*a));
            assert!(!a.title().is_empty());
        }
        assert_eq!(Action::from_id("nope"), None);
        for s in Scope::ALL {
            assert_eq!(Scope::from_id(s.id()), Some(*s));
        }
        assert_eq!(Scope::from_id("nope"), None);
    }
}
