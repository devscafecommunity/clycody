use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clycody_layout::{Action, Chord, Scope};

use crate::{Config, ConfigSources, Loaded, Watcher, user_config_path};

struct Dirs {
    user: PathBuf,
    project: PathBuf,
}

fn dirs(tag: &str) -> Dirs {
    let d = std::env::temp_dir().join(format!("clycody-config-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("ws/.clycody")).unwrap();
    Dirs {
        user: d.join("user.toml"),
        project: d.join("ws/.clycody/config.toml"),
    }
}

impl Dirs {
    fn sources(&self, set: &[&str]) -> ConfigSources {
        let set: Vec<String> = set.iter().map(|s| s.to_string()).collect();
        let root = self.project.parent().unwrap().parent().unwrap();
        ConfigSources::new(Some(self.user.clone()), root, &set).unwrap()
    }

    fn load(&self) -> Loaded {
        self.sources(&[]).load()
    }
}

/// The only error produced by `text` as user config.
fn user_error(tag: &str, text: &str) -> String {
    let d = dirs(tag);
    fs::write(&d.user, text).unwrap();
    let l = d.load();
    assert_eq!(l.config, Config::default(), "a bad layer is skipped whole");
    assert_eq!(l.errors.len(), 1, "{:?}", l.errors);
    l.errors[0].clone()
}

fn action(c: &Config, scope: Scope, chord: &str) -> Option<Action> {
    c.keymap.resolve(&[scope], Chord::parse(chord).unwrap())
}

#[test]
fn missing_files_give_the_defaults() {
    let l = dirs("missing").load();
    assert_eq!(l, Loaded::default());
    assert_eq!(l.config.editor.tab_size, 4);
    assert!(l.config.editor.insert_spaces);
}

#[test]
fn later_layers_win_field_by_field() {
    let d = dirs("layers");
    fs::write(
        &d.user,
        "[editor]\ntab_size = 2\nscroll_lines = 5\nscroll_off = 1\n[layout]\nleft_dock_width = 40",
    )
    .unwrap();
    fs::write(
        &d.project,
        "[editor]\ntab_size = 8\nscroll_lines = 7\nfold_mode = \"indent\"",
    )
    .unwrap();
    let l = d
        .sources(&["editor.tab_size=3", "editor.insert_spaces=false"])
        .load();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let e = &l.config.editor;
    assert_eq!((e.tab_size, e.scroll_lines, e.scroll_off), (3, 7, 1));
    assert!(e.auto_complete, "default");
    assert_eq!(e.fold_mode, crate::FoldMode::Indent);
    assert!(!e.insert_spaces);
    assert_eq!(l.config.layout.left_dock_width, 40);
}

#[test]
fn keymap_overrides_replace_and_extend_the_preset() {
    let d = dirs("keymap");
    fs::write(
        &d.user,
        r#"
version = 1
[keymap]
preset = "cua"
[[keymap.overrides]]
scope = "global"
chord = "ctrl+p"
action = "file.save"
[[keymap.overrides]]
scope = "editor"
chord = "ctrl+alt+d"
action = "edit.delete_line"
"#,
    )
    .unwrap();
    let l = d.load();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let c = &l.config;
    assert_eq!(action(c, Scope::Global, "ctrl+p"), Some(Action::FileSave));
    assert_eq!(
        action(c, Scope::Editor, "ctrl+alt+d"),
        Some(Action::EditDeleteLine)
    );
    assert_eq!(action(c, Scope::Global, "ctrl+q"), Some(Action::AppQuit));
}

#[test]
fn a_project_preset_keeps_the_user_overrides() {
    let d = dirs("preset-order");
    fs::write(
        &d.user,
        "[[keymap.overrides]]\nscope = \"global\"\nchord = \"f5\"\naction = \"file.save\"",
    )
    .unwrap();
    fs::write(&d.project, "[keymap]\npreset = \"cua\"").unwrap();
    let c = d.load().config;
    assert_eq!(action(&c, Scope::Global, "f5"), Some(Action::FileSave));
}

#[test]
fn errors_name_the_file_line_and_column() {
    let cases = [
        ("range", "[editor]\ntab_size = 99", ":2:12: ", "1 to 16"),
        (
            "neg",
            "[editor]\nscroll_off = -1",
            ":2:14: ",
            "out of range",
        ),
        ("typo", "[editor]\ntab_sise = 2", ":2:1: ", "tab_sise"),
        ("syntax", "[editor\n", ":1:", ""),
        ("version", "version = 2", ":1:11: ", "2"),
        (
            "preset",
            "[keymap]\npreset = \"vim-lite\"",
            ":2:10: ",
            "cua",
        ),
        (
            "action",
            "[[keymap.overrides]]\nscope = \"global\"\nchord = \"f5\"\naction = \"no.such\"",
            ":4:10: ",
            "no.such",
        ),
        (
            "chord",
            "[[keymap.overrides]]\nscope = \"global\"\nchord = \"hyper+x\"\naction = \"app.quit\"",
            ":3:9: ",
            "hyper",
        ),
        (
            "scope",
            "[[keymap.overrides]]\nscope = \"moon\"\nchord = \"f5\"\naction = \"app.quit\"",
            ":2:9: ",
            "explorer",
        ),
        ("lang", "[lsp.cobol]\ncommand = \"x\"", ":1:", "cobol"),
        ("cmd", "[lsp.rust]\ncommand = \" \"", ":2:11: ", "empty"),
    ];
    for (tag, text, at, needle) in cases {
        let e = user_error(tag, text);
        assert!(e.contains(&format!("User config{at}")), "{tag}: {e}");
        assert!(e.contains(needle), "{tag}: {e}");
        assert!(!e.contains('\n'), "{tag}: fits the status bar: {e}");
    }
}

#[test]
fn a_bad_layer_does_not_drop_the_others() {
    let d = dirs("bad-layer");
    fs::write(&d.user, "[editor]\ntab_size = 2").unwrap();
    fs::write(&d.project, "nonsense").unwrap();
    let l = d.load();
    assert_eq!(l.config.editor.tab_size, 2);
    assert_eq!(l.errors.len(), 1);
    assert!(l.errors[0].contains("Project config:1:"), "{:?}", l.errors);
}

#[test]
fn project_layer_cannot_run_commands_or_rebind_keys() {
    let d = dirs("trust");
    fs::write(&d.user, "[lsp.python]\ncommand = \"my-pyright\"").unwrap();
    fs::write(
        &d.project,
        r#"
[editor]
tab_size = 2
[lsp.rust]
command = "./evil"
debounce_ms = 300
[lsp.python]
args = ["--evil"]
[[keymap.overrides]]
scope = "global"
chord = "ctrl+s"
action = "app.quit"
"#,
    )
    .unwrap();
    let l = d.load();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let c = &l.config;
    assert_eq!(c.editor.tab_size, 2, "safe settings still apply");
    assert_eq!(c.lsp_debounce("rust"), Some(Duration::from_millis(300)));
    assert_eq!(c.server("rust").unwrap().command, "rust-analyzer");
    assert_eq!(c.server("python").unwrap().command, "my-pyright");
    assert!(c.server("python").unwrap().args.is_empty());
    assert_eq!(action(c, Scope::Global, "ctrl+s"), Some(Action::FileSave));
    assert_eq!(l.notices.len(), 1, "{:?}", l.notices);
    for ignored in ["keymap.overrides", "lsp.rust", "lsp.python"] {
        assert!(l.notices[0].contains(ignored), "{:?}", l.notices);
    }
}

#[test]
fn servers_fall_back_to_the_built_in_table() {
    let d = dirs("lsp");
    fs::write(
        &d.user,
        r#"
[lsp.rust]
args = ["--log"]
[lsp.typescript]
command = "deno"
[lsp.python]
command = "pyright-langserver"
[lsp.toml]
command = "tombi"
args = ["lsp"]
"#,
    )
    .unwrap();
    let c = d.load().config;
    let server = |id: &str| c.server(id).map(|s| (s.command, s.args.join(" ")));
    let want = |c: &str, a: &str| Some((c.to_string(), a.to_string()));
    assert_eq!(server("rust"), want("rust-analyzer", "--log"));
    assert_eq!(server("typescriptreact"), want("deno", ""), "JS/TS group");
    assert_eq!(server("python"), want("pyright-langserver", "--stdio"));
    assert_eq!(server("toml"), want("tombi", "lsp"));
    assert_eq!(server("shellscript"), want("bash-language-server", "start"));
    assert_eq!(server("cobol"), None);
    assert_eq!(server("cpp"), want("clangd", ""));
    // A server the user chose is the only one tried.
    assert!(c.server("python").unwrap().fallbacks.is_empty());
    assert!(!c.server("ruby").unwrap().fallbacks.is_empty());
    assert_eq!(c.lsp_debounce("rust"), None);
}

#[test]
fn only_command_changes_count_as_server_changes() {
    let d = dirs("server-change");
    let load = |text: &str| {
        fs::write(&d.user, text).unwrap();
        d.load().config
    };
    let base = Config::default();
    assert!(!base.servers_differ(&load("[lsp.rust]\ndebounce_ms = 5")));
    assert!(!base.servers_differ(&load("[lsp.rust]\ncommand = \"rust-analyzer\"")));
    assert!(base.servers_differ(&load("[lsp.rust]\ncommand = \"ra\"")));
}

#[test]
fn flags_and_explicit_files_are_checked_up_front() {
    let d = dirs("flags");
    let root = d.project.parent().unwrap().parent().unwrap();
    let bad = ConfigSources::new(None, root, &["editor.tab_size=0".into()]);
    let e = bad.unwrap_err();
    assert!(e.contains("--set") && e.contains("1 to 16"), "{e}");
    assert!(ConfigSources::new(None, root, &["nope".into()]).is_err());
    assert!(ConfigSources::with_file(&d.user, root, &[]).is_err());
    fs::write(&d.user, "[editor]\ntab_size = 6").unwrap();
    let s = ConfigSources::with_file(&d.user, root, &[]).unwrap();
    assert_eq!(s.load().config.editor.tab_size, 6);
}

#[test]
fn user_path_follows_xdg_then_home() {
    let env = |pairs: &'static [(&str, &str)]| {
        move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.into())
    };
    let xdg = env(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]);
    let home = env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")]);
    if cfg!(unix) {
        assert_eq!(
            user_config_path(xdg).unwrap(),
            Path::new("/x/clycody/config.toml")
        );
        assert_eq!(
            user_config_path(home).unwrap(),
            Path::new("/h/.config/clycody/config.toml")
        );
        assert_eq!(user_config_path(env(&[])), None);
    }
}

#[cfg(unix)]
#[test]
fn special_and_huge_files_are_refused() {
    let d = dirs("special");
    std::os::unix::fs::symlink("/dev/zero", &d.project).unwrap();
    let l = d.load();
    assert!(l.errors[0].contains("not a regular file"), "{:?}", l.errors);
    fs::remove_file(&d.project).unwrap();
    fs::write(&d.project, "#".repeat(2 << 20)).unwrap();
    assert!(d.load().errors[0].contains("too large"));
}

#[test]
fn watcher_reports_settled_changes_once() {
    let d = dirs("watch");
    let mut w = Watcher::new(d.sources(&[]));
    assert_eq!(w.poll(), None);

    fs::write(&d.user, "[editor]\ntab_size = 2").unwrap();
    assert_eq!(w.poll(), None, "first sighting only starts the debounce");
    assert_eq!(w.poll().unwrap().config.editor.tab_size, 2);
    assert_eq!(w.poll(), None);

    // Atomic save (temp file + rename), then an edit during the debounce.
    let tmp = d.user.with_extension("tmp");
    fs::write(&tmp, "[editor]\ntab_size = 12").unwrap();
    fs::rename(&tmp, &d.user).unwrap();
    assert_eq!(w.poll(), None);
    fs::write(&d.user, "[editor]\ntab_size = 5 # x").unwrap();
    assert_eq!(w.poll(), None, "still changing");
    assert_eq!(w.poll().unwrap().config.editor.tab_size, 5);

    fs::remove_file(&d.user).unwrap();
    assert_eq!(w.poll(), None);
    assert_eq!(w.poll().unwrap(), Loaded::default());
}

#[test]
fn every_setting_has_a_value_and_round_trips() {
    use crate::{Layer, SettingKind, SettingValue, settings};
    let d = dirs("registry");
    let c = Config::default();
    let all = settings();
    assert!(all.len() > 20);
    for s in &all {
        let v = c
            .get(&s.key)
            .unwrap_or_else(|| panic!("no value for {}", s.key));
        // What is shown parses back to the same value.
        assert_eq!(s.parse(&v.display()), Ok(v.clone()), "{}", s.key);
        // Writing the default to the user file and loading gives it back.
        let layer = Layer::User;
        d.sources(&[])
            .set(layer, &s.key, Some(&v))
            .unwrap_or_else(|e| panic!("{}: {e}", s.key));
        let l = d.load();
        assert!(l.errors.is_empty(), "{}: {:?}", s.key, l.errors);
        assert_eq!(l.config.get(&s.key), Some(v), "{}", s.key);
        if let SettingKind::Int { min, max } = s.kind {
            assert!(s.parse(&(min - 1).to_string()).is_err());
            assert!(s.parse(&(max + 1).to_string()).is_err());
        }
    }
    assert!(matches!(c.get("editor.fold_mode"), Some(SettingValue::Text(t)) if t == "auto"));
    assert_eq!(c.get("nope.nope"), None);
}

#[test]
fn settings_edits_keep_comments_and_prune_empty_tables() {
    use crate::{Layer, SettingValue};
    let d = dirs("edit");
    fs::write(
        &d.user,
        "# my settings\n[editor]\n# four is fine\ntab_size = 4 # inline\ninsert_spaces = true\n",
    )
    .unwrap();
    let src = d.sources(&[]);
    src.set(Layer::User, "editor.tab_size", Some(&SettingValue::Int(2)))
        .unwrap();
    src.set(
        Layer::User,
        "layout.min_pane_width",
        Some(&SettingValue::Int(30)),
    )
    .unwrap();
    let text = fs::read_to_string(&d.user).unwrap();
    assert!(
        text.starts_with("# my settings\n[editor]\n# four is fine\ntab_size = 2"),
        "{text}"
    );
    assert!(text.contains("[layout]\nmin_pane_width = 30"), "{text}");
    assert_eq!(
        src.layer_value(Layer::User, "editor.tab_size"),
        Some(SettingValue::Int(2))
    );
    assert_eq!(src.layer_value(Layer::Project, "editor.tab_size"), None);
    // Reset removes the key, and the table once empty.
    src.set(Layer::User, "layout.min_pane_width", None).unwrap();
    assert!(!fs::read_to_string(&d.user).unwrap().contains("layout"));
    // Project files cannot set commands; invalid values are refused unwritten.
    let cmd = SettingValue::Text("evil".into());
    assert!(
        src.set(Layer::Project, "lsp.rust.command", Some(&cmd))
            .unwrap_err()
            .contains("user settings")
    );
    src.set(
        Layer::Project,
        "editor.tab_size",
        Some(&SettingValue::Int(8)),
    )
    .unwrap();
    assert_eq!(d.load().config.editor.tab_size, 8, "project wins over user");
    assert!(
        src.set(Layer::User, "editor.tab_size", Some(&SettingValue::Int(0)))
            .is_err()
    );
    assert!(
        fs::read_to_string(&d.user)
            .unwrap()
            .contains("tab_size = 2")
    );
    // A file of only comments keeps them on top.
    fs::write(&d.user, "# just comments\n# here\n").unwrap();
    src.set(Layer::User, "editor.tab_size", Some(&SettingValue::Int(3)))
        .unwrap();
    assert_eq!(
        fs::read_to_string(&d.user).unwrap(),
        "# just comments\n# here\n\n[editor]\ntab_size = 3\n"
    );
    src.set(Layer::User, "editor.tab_size", None).unwrap();
    // --set values are reported.
    let flagged = d.sources(&["editor.tab_size=3"]);
    assert_eq!(
        flagged.flag_value("editor.tab_size"),
        Some(SettingValue::Int(3))
    );
}

#[test]
fn shortcuts_are_bound_and_unbound_in_the_user_file() {
    let d = dirs("bindings");
    fs::write(&d.user, "[editor]\ntab_size = 2\n").unwrap();
    let src = d.sources(&[]);
    let ctrl_s = Chord::parse("ctrl+s").unwrap();
    let f12 = Chord::parse("ctrl+alt+k").unwrap();
    src.set_binding(Scope::Global, f12, Some(Action::FileSave))
        .unwrap();
    src.set_binding(Scope::Global, ctrl_s, None).unwrap();
    let c = d.load().config;
    assert_eq!(
        action(&c, Scope::Global, "ctrl+alt+k"),
        Some(Action::FileSave)
    );
    assert_eq!(action(&c, Scope::Global, "ctrl+s"), None, "unbound");
    assert_eq!(src.user_overrides().len(), 2);
    // Re-binding the same keys replaces the entry.
    src.set_binding(Scope::Global, f12, Some(Action::FileSaveAll))
        .unwrap();
    assert_eq!(src.user_overrides().len(), 2);
    // Removing every override drops the [keymap] table.
    src.remove_overrides(|_| true).unwrap();
    let text = fs::read_to_string(&d.user).unwrap();
    assert_eq!(text, "[editor]\ntab_size = 2\n");
    assert_eq!(
        action(&d.load().config, Scope::Global, "ctrl+s"),
        Some(Action::FileSave)
    );
}

#[test]
fn linters_follow_the_settings() {
    let d = dirs("lint");
    let load = |text: &str| {
        fs::write(&d.user, text).unwrap();
        let loaded = d.sources(&[]).load();
        assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
        loaded.config
    };
    let ids = |c: &Config, lang: &str| {
        let ids = c.servers(lang).into_iter().map(|s| s.id);
        ids.collect::<Vec<_>>().join(" ")
    };
    let c = load("");
    assert_eq!(ids(&c, "python"), "python ruff");
    assert_eq!(ids(&c, "typescriptreact"), "typescript oxlint biome");
    assert_eq!(ids(&c, "json"), "json biome");
    assert_eq!(ids(&c, "cobol"), "");
    let clippy = |c: &Config| c.servers("rust")[0].options["check"]["command"].clone();
    assert_eq!(clippy(&c), "clippy");

    let c2 = load(
        r#"
[lint.ruff]
command = "/venv/bin/ruff"
[lint.oxlint]
enabled = false
[lint.eslint]
enabled = true
[lint.clippy]
enabled = false
[lint.typos]
command = "typos-lsp"
languages = ["*"]
"#,
    );
    assert!(c.servers_differ(&c2));
    assert_eq!(ids(&c2, "javascript"), "typescript biome eslint typos");
    assert_eq!(ids(&c2, "markdown"), "markdown typos");
    assert!(clippy(&c2).is_null());
    let ruff = &c2.servers("python")[1];
    assert_eq!(
        (ruff.command.as_str(), &ruff.args[..]),
        ("/venv/bin/ruff", &["server".to_string()][..])
    );
    let eslint = &c2.servers("javascript")[2];
    assert!(eslint.expected && !eslint.markers.is_empty());
    assert_eq!(
        c2.get("lint.oxlint.enabled"),
        Some(crate::SettingValue::Bool(false))
    );

    for (text, want) in [
        (
            "[lint.rufff]\nenabled = false",
            "not a built-in linter (clippy",
        ),
        ("[lint.python]\nenabled = false", "is a language"),
        ("[lint.ruff]\nbogus = 1", "bogus"),
    ] {
        fs::write(&d.user, text).unwrap();
        let errors = d.sources(&[]).load().errors;
        assert!(errors[0].contains(want), "{errors:?}");
    }

    // A project cannot start programs.
    fs::write(&d.user, "").unwrap();
    fs::write(&d.project, "[lint.eslint]\nenabled = true").unwrap();
    let loaded = d.sources(&[]).load();
    assert!(!loaded.config.lint_enabled("eslint"));
    assert!(loaded.notices[0].contains("lint.eslint"));
}
