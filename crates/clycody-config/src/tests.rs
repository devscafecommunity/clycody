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
