use std::fs;

use crate::{Color, Kind, Style, TOKENS, ThemeSet, rgb_to_256};

fn rgb(c: Option<Color>) -> (f64, f64, f64) {
    match c {
        Some(Color::Rgb(r, g, b)) => (f64::from(r), f64::from(g), f64::from(b)),
        other => panic!("expected an RGB colour, got {other:?}"),
    }
}

fn luminance((r, g, b): (f64, f64, f64)) -> f64 {
    let lin = |c: f64| {
        let c = c / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn every_builtin_resolves_cleanly_and_sets_every_token() {
    let set = ThemeSet::builtin();
    assert!(set.errors.is_empty(), "{:?}", set.errors);
    let list = set.list();
    assert!(list.len() >= 17, "{}", list.len());
    for info in &list {
        assert!(info.builtin);
        let (theme, warnings) = set.resolve(&info.id).unwrap();
        assert!(warnings.is_empty(), "{}: {warnings:?}", info.id);
        for (token, _) in TOKENS {
            assert!(
                theme.styles.contains_key(*token),
                "{} lacks {token}",
                info.id
            );
        }
        assert_eq!(theme.name, info.name);
    }
    // The default keeps the terminal's background.
    let (dark, _) = set.resolve("dark").unwrap();
    assert_eq!(dark.style("editor"), Style::default());
    assert_eq!(dark.style("syntax.keyword").fg, Some(Color::Indexed(176)));
    assert_eq!(set.resolve("light").unwrap().0.kind, Kind::Light);
}

#[test]
fn builtin_themes_are_readable() {
    let set = ThemeSet::builtin();
    let mut bad = Vec::new();
    for info in set.list().into_iter().filter(|i| i.id != "dark") {
        let (t, _) = set.resolve(&info.id).unwrap();
        let bg = rgb(t.style("editor").bg);
        let text = contrast(rgb(t.style("editor").fg), bg);
        let high = info.id == "flashbang" || info.id == "nightsqueeze";
        let min_text = if high { 15.0 } else { 7.0 };
        if text < min_text {
            bad.push(format!("{}: text contrast {text:.1}", info.id));
        }
        for (token, _) in TOKENS
            .iter()
            .filter(|(k, _)| k.starts_with("syntax.") || k.starts_with("diagnostic."))
        {
            let fg = rgb(t.style(token).fg);
            let c = contrast(fg, bg);
            let min = match *token {
                "syntax.comment" | "diagnostic.hint" if info.id == "midnight" => 2.0,
                "syntax.comment" | "diagnostic.hint" => 2.5,
                _ if high => 4.5,
                _ if info.id == "midnight" => 3.0,
                _ => 3.5,
            };
            if c < min {
                bad.push(format!("{} {token}: contrast {c:.2} < {min}", info.id));
            }
        }
        // Status bar text stays readable.
        let s = t.style("statusBar");
        let sc = contrast(rgb(s.fg), rgb(s.bg));
        if sc < 4.5 {
            bad.push(format!("{} status bar {sc:.2}", info.id));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Linear-RGB simulation of a colour-vision deficiency (Viénot 1999 for
/// protan/deutan, Brettel-style approximation for tritan).
fn simulate(c: (f64, f64, f64), kind: &str) -> (f64, f64, f64) {
    let lin = |v: f64| {
        let v = v / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c.0), lin(c.1), lin(c.2));
    let m: [[f64; 3]; 3] = match kind {
        "protan" => [
            [0.11238, 0.88762, 0.0],
            [0.11238, 0.88762, 0.0],
            [0.00401, -0.00401, 1.0],
        ],
        "deutan" => [
            [0.29275, 0.70725, 0.0],
            [0.29275, 0.70725, 0.0],
            [-0.02234, 0.02234, 1.0],
        ],
        _ => [
            [1.0, 0.14461, -0.14461],
            [0.0, 0.85924, 0.14076],
            [0.0, 0.85924, 0.14076],
        ],
    };
    let out = |row: [f64; 3]| {
        (row[0] * r + row[1] * g + row[2] * b)
            .clamp(0.0, 1.0)
            .powf(1.0 / 2.2)
            * 255.0
    };
    (out(m[0]), out(m[1]), out(m[2]))
}

fn distance(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

#[test]
fn colour_vision_themes_keep_meanings_apart() {
    let set = ThemeSet::builtin();
    let pairs = [
        ("diagnostic.error", "diagnostic.warning"),
        ("diagnostic.error", "diagnostic.info"),
        ("diagnostic.warning", "diagnostic.info"),
        ("syntax.keyword", "syntax.string"),
        ("syntax.function", "syntax.string"),
        ("syntax.keyword", "syntax.function"),
    ];
    for (id, kind) in [
        ("colorblind-deuteranomaly", "deutan"),
        ("colorblind-deuteranopia", "deutan"),
        ("colorblind-protanomaly", "protan"),
        ("colorblind-protanopia", "protan"),
        ("colorblind-tritanomaly", "tritan"),
        ("colorblind-tritanopia", "tritan"),
    ] {
        let (t, _) = set.resolve(id).unwrap();
        for (a, b) in pairs {
            let (sa, sb) = (t.style(a), t.style(b));
            let d = distance(simulate(rgb(sa.fg), kind), simulate(rgb(sb.fg), kind));
            // Attributes (bold, underline…) count as a difference too.
            let attrs = (sa.bold, sa.underline, sa.italic, sa.reversed)
                != (sb.bold, sb.underline, sb.italic, sb.reversed);
            assert!(
                d >= 45.0 || (attrs && d >= 25.0),
                "{id}: {a} vs {b} look alike ({d:.0})"
            );
        }
    }
    // Without colour, lightness and attributes carry the meaning.
    for id in ["colorblind-monochromacy", "colorblind-achromatopsia"] {
        let (t, _) = set.resolve(id).unwrap();
        for (a, b) in pairs {
            let (sa, sb) = (t.style(a), t.style(b));
            let dl = (luminance(rgb(sa.fg)) - luminance(rgb(sb.fg))).abs();
            let attrs = (sa.bold, sa.underline, sa.italic, sa.reversed)
                != (sb.bold, sb.underline, sb.italic, sb.reversed);
            assert!(attrs || dl > 0.15, "{id}: {a} vs {b}");
        }
    }
}

#[test]
fn extends_palettes_and_dotted_fallback() {
    let mut set = ThemeSet::builtin();
    set.add(
        "base",
        r##"{ "name": "Base", "type": "dark",
             "palette": { "accent": "#ff0000", "alias": "$accent" },
             "styles": { "syntax.keyword": { "fg": "$alias", "bold": true }, "statusBar": { "bg": "$accent" } } }"##,
    )
    .unwrap();
    set.add(
        "child",
        r##"{ "name": "Child", "extends": "base",
             "palette": { "accent": "#00ff00" },
             "styles": { "syntax.keyword": { "italic": true }, "syntax.keyword.control": "red" } }"##,
    )
    .unwrap();
    let (t, w) = set.resolve("child").unwrap();
    assert!(w.is_empty(), "{w:?}");
    // The child's palette recolours the parent's styles; fields merge.
    let kw = t.style("syntax.keyword");
    assert_eq!(kw.fg, Some(Color::Rgb(0, 255, 0)));
    assert_eq!((kw.bold, kw.italic), (Some(true), Some(true)));
    assert_eq!(t.style("statusBar").bg, Some(Color::Rgb(0, 255, 0)));
    // Finer tokens fall back to their parent; the rest comes from dark.
    assert_eq!(
        t.style("syntax.keyword.control").fg,
        Some(Color::Indexed(1))
    );
    assert_eq!(t.style("syntax.keyword.unknown").fg, kw.fg);
    assert_eq!(t.style("syntax.string").fg, Some(Color::Indexed(173)));
    assert_eq!(t.kind, Kind::Dark);
    // A light theme without "extends" inherits light.
    set.add("pale", r#"{ "name": "Pale", "type": "light" }"#)
        .unwrap();
    let (pale, _) = set.resolve("pale").unwrap();
    assert_eq!(
        pale.style("editor"),
        set.resolve("light").unwrap().0.style("editor")
    );
}

#[test]
fn problems_are_reported_precisely() {
    let mut set = ThemeSet::builtin();
    let err = set
        .add("bad", "{ \"name\": \"x\",\n  \"styles\": { ] }")
        .unwrap_err();
    assert!(err.starts_with("line 2, column"), "{err}");
    assert!(
        set.add("bad", r#"{ "styles": {} }"#)
            .unwrap_err()
            .contains("name")
    );
    assert!(
        set.add("bad", r#"{ "name": "x", "type": "blue" }"#)
            .is_err()
    );
    assert!(
        set.add("bad", r#"{ "name": "x", "terminal": { "ansi": ["red"] } }"#)
            .unwrap_err()
            .contains("16")
    );
    // Warnings: unknown token, unknown section, bad colour, bad field.
    set.add(
        "odd",
        r##"{ "name": "Odd", "sounds": {}, "styles": {
              "sytnax.keyword": "red", "syntax.string": "#12", "syntax.number": { "colour": 1 },
              "syntax.type": "$nope" } }"##,
    )
    .unwrap();
    let (_, w) = set.resolve("odd").unwrap();
    let all = w.join("\n");
    for needle in [
        "unknown token sytnax.keyword",
        "\"sounds\" is not supported",
        "\"#12\" is not a colour",
        "unknown field \"colour\"",
        "unknown palette colour $nope",
    ] {
        assert!(all.contains(needle), "missing {needle:?} in\n{all}");
    }
    // Inheritance errors.
    set.add("a", r#"{ "name": "A", "extends": "b" }"#).unwrap();
    set.add("b", r#"{ "name": "B", "extends": "a" }"#).unwrap();
    assert!(set.resolve("a").unwrap_err().contains("loop"));
    set.add("c", r#"{ "name": "C", "extends": "nowhere" }"#)
        .unwrap();
    assert!(
        set.resolve("c")
            .unwrap_err()
            .contains("unknown theme nowhere")
    );
    assert!(set.resolve("missing").is_err());
}

#[test]
fn user_folder_adds_and_replaces_themes() {
    let dir = std::env::temp_dir().join(format!("clycody-themes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Mine.json"), r##"{ "name": "Mine", "extends": "dracula", "styles": { "editor": { "bg": "#000000" } } }"##).unwrap();
    fs::write(
        dir.join("dark.json"),
        r#"{ "name": "My Dark", "extends": "light" }"#,
    )
    .unwrap();
    fs::write(dir.join("broken.json"), "{").unwrap();
    fs::write(dir.join("notes.txt"), "ignored").unwrap();
    let set = ThemeSet::load(Some(&dir));
    assert_eq!(set.errors.len(), 1, "{:?}", set.errors);
    assert!(set.errors[0].contains("broken.json"));
    let mine = set.list().into_iter().find(|i| i.id == "mine").unwrap();
    assert!(!mine.builtin);
    let (t, _) = set.resolve("MINE").unwrap();
    assert_eq!(t.style("editor").bg, Some(Color::Rgb(0, 0, 0)));
    assert_eq!(
        t.style("syntax.keyword").fg,
        Some(Color::Rgb(0xff, 0x79, 0xc6)),
        "from dracula"
    );
    assert_eq!(t.path.as_deref(), Some(dir.join("Mine.json").as_path()));
    // A user file named like a built-in replaces it.
    assert_eq!(set.resolve("dark").unwrap().0.name, "My Dark");
    assert!(set.contains("dracula"));
}

#[test]
fn rgb_maps_to_the_nearest_256_colour() {
    assert_eq!(rgb_to_256(0, 0, 0), 16);
    assert_eq!(rgb_to_256(255, 255, 255), 231);
    assert_eq!(rgb_to_256(255, 0, 0), 196);
    assert_eq!(rgb_to_256(0x80, 0x80, 0x80), 244);
    assert_eq!(rgb_to_256(0x28, 0x2a, 0x36), 235);
}

#[test]
fn the_json_schema_and_docs_list_every_token_and_theme() {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/");
    let schema = fs::read_to_string(format!("{docs}theme.schema.json")).unwrap();
    let schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
    let props = &schema["properties"]["styles"]["properties"];
    let guide = fs::read_to_string(format!("{docs}themes.md")).unwrap();
    for (token, _) in TOKENS {
        assert!(props.get(*token).is_some(), "schema lacks {token}");
        assert!(
            guide.contains(&format!("| `{token}` |")),
            "themes.md lacks {token}"
        );
    }
    for info in ThemeSet::builtin().list() {
        assert!(
            guide.contains(&format!("| `{}` |", info.id)),
            "themes.md lacks {}",
            info.id
        );
    }
    let icons = &schema["properties"]["icons"]["properties"];
    for field in [
        "file",
        "folder",
        "folderOpen",
        "extensions",
        "names",
        "folders",
        "actions",
    ] {
        assert!(icons.get(field).is_some(), "schema lacks icons.{field}");
        assert!(guide.contains(&format!("| `{field}` |")), "{field}");
    }
}

fn icon_theme(json: &str) -> (crate::Theme, Vec<String>) {
    let mut set = ThemeSet::builtin();
    set.add("t", json).unwrap();
    set.resolve("t").unwrap()
}

#[test]
fn every_theme_has_icons_in_its_own_colours() {
    let set = ThemeSet::builtin();
    for info in set.list() {
        let (t, _) = set.resolve(&info.id).unwrap();
        let rust = t.icons.file("main.rs");
        assert_eq!(rust.nerd, "\u{e7a8}", "{}", info.id);
        assert_eq!(rust.unicode, "◆");
        assert_eq!(rust.fg, t.style("syntax.escape").fg, "{}", info.id);
    }
}

#[test]
fn icons_match_names_then_the_longest_extension() {
    let (t, warnings) = icon_theme(
        r##"{ "name": "T", "icons": {
            "extensions": { "test.ts, .spec.ts": "T", "RS": "R" },
            "names": { "Main.rs": "M" },
            "folders": { "src": "S" }
        } }"##,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let file = |n: &str| t.icons.file(n).nerd.as_str();
    assert_eq!(file("main.rs"), "M", "names win; case does not matter");
    assert_eq!(file("lib.rs"), "R");
    assert_eq!(file("app.spec.ts"), "T");
    assert_eq!(file("app.ts"), "\u{e628}");
    assert_eq!(file("Cargo.lock"), "\u{f023}");
    assert_eq!(file(".gitignore"), "\u{e702}");
    for plain in ["what", "x.unknown", "", ".", "rs"] {
        assert_eq!(file(plain), "\u{f016}", "{plain}");
    }
    assert_eq!(t.icons.folder("SRC", false).nerd, "S");
    assert_eq!(t.icons.folder("lib", false).nerd, "\u{f07b}");
    assert_eq!(t.icons.folder("lib", true).nerd, "\u{f07c}");
}

#[test]
fn icons_inherit_field_by_field() {
    let mut set = ThemeSet::builtin();
    set.add(
        "parent",
        r##"{ "name": "P", "extends": "dracula", "palette": { "hot": "#ff0000" },
            "icons": { "extensions": { "rs": { "fg": "$hot" }, "foo": { "nerd": "F" } } } }"##,
    )
    .unwrap();
    set.add(
        "child",
        r##"{ "name": "C", "extends": "parent", "palette": { "hot": "#00ff00" },
            "styles": { "editor.dim": "#010203" },
            "icons": { "file": { "unicode": "-" }, "extensions": { "rs": "🦀" } } }"##,
    )
    .unwrap();
    let (t, warnings) = set.resolve("child").unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let rust = t.icons.file("a.rs");
    assert_eq!((rust.nerd.as_str(), rust.unicode.as_str()), ("🦀", "🦀"));
    assert_eq!(rust.fg, Some(Color::Rgb(0, 255, 0)), "the child's palette");
    // What an entry does not set comes from the generic icon.
    let foo = t.icons.file("a.foo");
    assert_eq!((foo.nerd.as_str(), foo.unicode.as_str()), ("F", "-"));
    assert_eq!(foo.fg, Some(Color::Rgb(1, 2, 3)), "tokens follow the theme");
}

#[test]
fn bad_icons_are_warnings_and_keep_the_inherited_one() {
    let (t, warnings) = icon_theme(
        r##"{ "name": "T", "icons": {
            "extensions": {
                "rs": "abc", "py": "\u001b", "go": { "fg": "$nope" }, "ts": 5,
                "lua": { "size": 2 }, "md": ""
            },
            "sounds": {}
        } }"##,
    );
    let all = warnings.join("\n");
    for part in [
        "extensions.rs: \"abc\" is too wide",
        "extensions.py: ",
        "extensions.go: unknown palette colour $nope",
        "extensions.ts: ",
        "unknown field \"size\"",
        "icons.sounds",
    ] {
        assert!(all.contains(part), "{part} not in:\n{all}");
    }
    for (name, glyph) in [
        ("a.rs", "\u{e7a8}"),
        ("a.py", "\u{e73c}"),
        ("a.go", "\u{e627}"),
    ] {
        assert_eq!(t.icons.file(name).nerd, glyph);
    }
    assert_eq!(t.icons.file("a.md").nerd, "", "an empty icon hides it");
    let mut set = ThemeSet::builtin();
    assert!(set.add("x", r#"{ "name": "X", "icons": [] }"#).is_err());
}

#[test]
fn the_documented_icon_example_loads() {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/themes.md");
    let guide = fs::read_to_string(docs).unwrap();
    let example = guide
        .split("```json\n")
        .filter_map(|part| part.split("```").next())
        .find(|json| json.contains("\"icons\""))
        .unwrap();
    let (t, warnings) = icon_theme(example);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(t.icons.file("a.rs").nerd, "🦀");
    assert_eq!(t.icons.file("a.test.ts").nerd, "\u{f0c3}");
}

#[test]
fn quick_actions_have_icons_a_theme_can_change() {
    let (t, warnings) =
        icon_theme(r##"{ "name": "T", "icons": { "actions": { "search": "S" } } }"##);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(t.icons.action("search").unwrap().nerd, "S");
    for name in ["search", "terminal", "agents"] {
        let icon = t.icons.action(name).unwrap();
        assert!(!icon.nerd.is_empty() && !icon.unicode.is_empty(), "{name}");
    }
    assert!(t.icons.action("what").is_none());
}
