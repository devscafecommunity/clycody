use std::path::Path;

use clycody_core::{CharRange, Edit};
use ropey::Rope;

use super::*;

fn spans(syntax: &Syntax, rope: &Rope) -> Vec<(String, Highlight)> {
    let hl = syntax.highlights(rope, 0..rope.len_chars());
    let text: Vec<char> = rope.chars().collect();
    let mut out: Vec<(String, Highlight)> = Vec::new();
    let mut i = 0;
    while i < hl.len() {
        if let Some(k) = hl[i] {
            let mut j = i;
            while j < hl.len() && hl[j] == Some(k) {
                j += 1;
            }
            out.push((text[i..j].iter().collect(), k));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn has(spans: &[(String, Highlight)], text: &str, kind: Highlight) -> bool {
    spans.iter().any(|(t, k)| t == text && *k == kind)
}

#[test]
fn detects_languages() {
    let cases = [
        ("src/main.rs", Some(Lang::Rust)),
        ("a.py", Some(Lang::Python)),
        ("x.JSX", Some(Lang::JavaScript)),
        ("x.ts", Some(Lang::TypeScript)),
        ("x.tsx", Some(Lang::Tsx)),
        ("package.json", Some(Lang::Json)),
        ("Cargo.toml", Some(Lang::Toml)),
        ("Cargo.lock", Some(Lang::Toml)),
        ("run.sh", Some(Lang::Bash)),
        (".bashrc", Some(Lang::Bash)),
        ("main.go", Some(Lang::Go)),
        ("a.h", Some(Lang::C)),
        ("a.HPP", Some(Lang::Cpp)),
        ("Gemfile", Some(Lang::Ruby)),
        ("ci.yml", Some(Lang::Yaml)),
        ("x.scss", Some(Lang::Scss)),
        ("README.md", Some(Lang::Markdown)),
        ("Dockerfile.dev", Some(Lang::Dockerfile)),
        ("prod.dockerfile", Some(Lang::Dockerfile)),
        ("Makefile", None),
    ];
    for (p, want) in cases {
        assert_eq!(Lang::from_path(Path::new(p)), want, "{p}");
    }
    assert_eq!(Lang::Tsx.name(), "TSX");
    assert_eq!(Lang::Bash.id(), "shellscript");
    for lang in Lang::ALL {
        assert_eq!(Lang::from_name(lang.id()), Some(*lang));
    }
}

#[test]
fn every_default_language_loads() {
    use Lang::{Dockerfile, Less, Markdown, Scss, Svelte};
    for lang in Lang::ALL {
        if [Scss, Less, Markdown, Dockerfile, Svelte].contains(lang) {
            assert!(Syntax::new(*lang).is_none(), "{lang:?} has no grammar");
            continue;
        }
        assert!(
            lang.is_available(),
            "{lang:?} grammar or highlight query failed to load"
        );
        let s = Syntax::new(*lang).unwrap();
        assert_eq!(s.lang(), *lang);
    }
}

#[test]
fn highlights_rust() {
    let rope =
        Rope::from_str("// hi\nfn main() {\n    let s = \"x\\n\";\n    println!(\"{}\", 42);\n}\n");
    let mut s = Syntax::new(Lang::Rust).unwrap();
    assert!(!s.is_parsed());
    assert!(
        s.highlights(&rope, 0..10).iter().all(Option::is_none),
        "no tree yet"
    );
    s.parse(&rope);
    assert!(s.is_parsed());
    let sp = spans(&s, &rope);
    assert!(has(&sp, "// hi", Highlight::Comment), "{sp:?}");
    assert!(has(&sp, "fn", Highlight::Keyword), "{sp:?}");
    assert!(has(&sp, "main", Highlight::Function), "{sp:?}");
    assert!(has(&sp, "\\n", Highlight::Escape), "{sp:?}");
    // The upstream Rust query captures literals as `@constant.builtin`.
    assert!(has(&sp, "42", Highlight::Constant), "{sp:?}");
    assert!(
        sp.iter()
            .any(|(t, k)| t.starts_with("println") && *k == Highlight::Macro),
        "{sp:?}"
    );
}

#[test]
fn highlights_are_limited_to_the_range() {
    let rope = Rope::from_str("fn a() {}\nfn b() {}\n");
    let mut s = Syntax::new(Lang::Rust).unwrap();
    s.parse(&rope);
    let hl = s.highlights(&rope, 10..20);
    assert_eq!(hl.len(), 10);
    assert_eq!(hl[0], Some(Highlight::Keyword));
    assert_eq!(
        s.highlights(&rope, 15..999).len(),
        5,
        "clamped to the document"
    );
    assert!(s.highlights(&rope, 50..60).is_empty());
}

#[test]
fn incremental_parse_matches_full_parse() {
    let text = "fn main() {\n    let x = 1;\n}\n";
    let mut rope = Rope::from_str(text);
    let mut inc = Syntax::new(Lang::Rust).unwrap();
    inc.parse(&rope);
    let edits = vec![
        Edit::replace(CharRange::new(16, 17), "value"),
        Edit::insert(0, "// head\n"),
        Edit::insert(0, "é"),
    ];
    let ie = input_edits(&rope, &edits);
    assert_eq!(ie.len(), 3);
    assert_eq!(ie[0].start_position, Point { row: 1, column: 4 });
    assert_eq!(ie[2].new_end_byte, 2, "byte offsets, not chars");
    for e in &edits {
        rope.remove(e.range.start..e.range.end);
        rope.insert(e.range.start, &e.text);
    }
    inc.edit(&ie);
    inc.parse(&rope);
    let mut full = Syntax::new(Lang::Rust).unwrap();
    full.parse(&rope);
    assert_eq!(spans(&inc, &rope), spans(&full, &rope));
    assert!(has(&spans(&inc, &rope), "// head", Highlight::Comment));
    inc.invalidate();
    assert!(!inc.is_parsed());
    inc.edit(&ie); // no tree: no-op
}

#[test]
fn other_languages_highlight() {
    let cases: &[(Lang, &str, &str, Highlight)] = &[
        (
            Lang::Python,
            "def f():\n    return 1\n",
            "def",
            Highlight::Keyword,
        ),
        (
            Lang::JavaScript,
            "const a = 'x';\n",
            "'x'",
            Highlight::String,
        ),
        (
            Lang::TypeScript,
            "let n: number = 1;\n",
            "number",
            Highlight::Type,
        ),
        (
            Lang::Tsx,
            "const e = <div/>;\n",
            "const",
            Highlight::Keyword,
        ),
        (Lang::Json, "{\"k\": true}\n", "true", Highlight::Constant),
        (
            Lang::Toml,
            "[package]\nname = \"x\"\n",
            "\"x\"",
            Highlight::String,
        ),
        (Lang::Bash, "echo hi # c\n", "# c", Highlight::Comment),
        (Lang::Go, "package a\n", "package", Highlight::Keyword),
        (Lang::C, "int a = 1;\n", "int", Highlight::Type),
        (Lang::Cpp, "class A {};\n", "class", Highlight::Keyword),
        (Lang::Cpp, "int a = 1;\n", "int", Highlight::Type),
        (Lang::Java, "class A {}\n", "class", Highlight::Keyword),
        (Lang::CSharp, "class A {}\n", "class", Highlight::Keyword),
        (Lang::Php, "<?php echo 'x';\n", "echo", Highlight::Keyword),
        (Lang::Ruby, "def a\nend\n", "def", Highlight::Keyword),
        (Lang::Lua, "local a = 'x'\n", "'x'", Highlight::String),
        (Lang::Zig, "const a = 1;\n", "const", Highlight::Keyword),
        (Lang::Yaml, "a: 1 # c\n", "# c", Highlight::Comment),
        (Lang::Html, "<p class=\"x\">a</p>\n", "p", Highlight::Tag),
        (
            Lang::Css,
            "/* c */ a { color: red; }\n",
            "color",
            Highlight::Property,
        ),
    ];
    for (lang, src, text, kind) in cases {
        let rope = Rope::from_str(src);
        let mut s = Syntax::new(*lang).unwrap();
        s.parse(&rope);
        let sp = spans(&s, &rope);
        assert!(has(&sp, text, *kind), "{lang:?}: {sp:?}");
    }
}

#[test]
fn capture_names_map() {
    assert_eq!(
        Highlight::from_capture("function.macro"),
        Some(Highlight::Macro)
    );
    assert_eq!(
        Highlight::from_capture("function.method.call"),
        Some(Highlight::Function)
    );
    assert_eq!(
        Highlight::from_capture("string.special.key"),
        Some(Highlight::Escape)
    );
    assert_eq!(
        Highlight::from_capture("variable.builtin"),
        Some(Highlight::Builtin)
    );
    assert_eq!(Highlight::from_capture("variable"), None);
    assert_eq!(Highlight::from_capture("embedded"), None);
    for n in [
        "keyword",
        "type.builtin",
        "number",
        "constant.builtin",
        "comment",
        "property",
        "operator",
        "punctuation.bracket",
        "attribute",
        "label",
        "tag",
        "escape",
        "character",
        "boolean",
        "module",
    ] {
        assert!(Highlight::from_capture(n).is_some(), "{n}");
    }
    assert!(format!("{:?}", Syntax::new(Lang::Json).unwrap()).contains("Json"));
}

#[test]
fn fold_ranges_follow_the_tree() {
    let src = "/// Docs\n/// more\nfn main() {\n    let v = vec![\n        1,\n    ];\n    if true { x(); }\n}\n\nstruct S {\n    a: i32,\n}\n";
    let rope = Rope::from_str(src);
    let mut s = Syntax::new(Lang::Rust).unwrap();
    assert!(
        s.fold_ranges(&rope).is_empty(),
        "nothing before the first parse"
    );
    s.parse(&rope);
    let ranges = s.fold_ranges(&rope);
    // fn body without its `}`, the vec! literal, the struct; not the one-line `if`.
    assert!(ranges.contains(&(2, 6, false)), "{ranges:?}");
    assert!(ranges.contains(&(3, 4, false)), "{ranges:?}");
    assert!(ranges.contains(&(9, 10, false)), "{ranges:?}");
    assert!(!ranges.iter().any(|r| r.0 == 6));
    let starts: Vec<usize> = ranges.iter().map(|r| r.0).collect();
    let mut dedup = starts.clone();
    dedup.dedup();
    assert_eq!(starts, dedup, "one range per start line");

    let py = Rope::from_str("def f():\n    if x:\n        pass\n    return 1\n");
    let mut s = Syntax::new(Lang::Python).unwrap();
    s.parse(&py);
    assert_eq!(s.fold_ranges(&py), vec![(0, 3, false), (1, 2, false)]);
}

#[test]
fn fence_names() {
    assert_eq!(Lang::from_name("rust"), Some(Lang::Rust));
    assert_eq!(Lang::from_name("rust,ignore"), Some(Lang::Rust));
    assert_eq!(Lang::from_name("Py"), Some(Lang::Python));
    assert_eq!(Lang::from_name("sh title=x"), Some(Lang::Bash));
    assert_eq!(Lang::from_name("ts{1,3}"), Some(Lang::TypeScript));
    assert_eq!(Lang::from_name("text"), None);
    assert_eq!(Lang::from_name(""), None);
}

#[test]
fn brackets_come_from_the_code_only() {
    let cases: &[(Lang, &str, &str)] = &[
        (
            Lang::Rust,
            "#[a]\nfn f() { \"(\"; '{'; /* [ */ }\n",
            "[](){}",
        ),
        (
            Lang::Php,
            "<p>:)</p><?php $a = [\"{$b['c']}\", ')'];\n",
            "[{[]}]",
        ),
        (Lang::JavaScript, "f(`(${a[0]}`, /[(]/); // {\n", "({[]})"),
        (
            Lang::Bash,
            "case $a in\n  x) b=\"$(c ${d})\" ;;\nesac\n",
            "({})",
        ),
        (Lang::Ruby, "f(\"#{a[0]}\")\n", "({[]})"),
    ];
    for (lang, src, want) in cases {
        let rope = Rope::from_str(src);
        let mut s = Syntax::new(*lang).unwrap();
        s.parse(&rope);
        let found = s.brackets(&rope);
        let text: String = found.iter().map(|(_, c)| c).collect();
        assert_eq!(text, *want, "{lang:?}");
        assert!(found.iter().all(|(pos, c)| rope.char(*pos) == *c));
    }
}

#[test]
fn grammars_know_their_keywords() {
    for (lang, some) in [
        (Lang::Php, ["foreach", "function"]),
        (Lang::Rust, ["match", "impl"]),
        (Lang::Python, ["lambda", "while"]),
        (Lang::Tsx, ["interface", "return"]),
    ] {
        let all = lang.keywords();
        assert!(some.iter().all(|k| all.contains(k)), "{lang:?}: {all:?}");
    }
    assert!(Lang::Markdown.keywords().is_empty());
}

#[test]
fn sql() {
    let src = "SELECT name, 1 FROM users WHERE x = 'a;b'; -- end\n";
    let rope = Rope::from_str(src);
    let mut s = Syntax::new(Lang::Sql).unwrap();
    s.parse(&rope);
    let kinds = s.highlights(&rope, 0..rope.len_chars());
    let at = |text: &str| kinds[src.find(text).unwrap()];
    assert_eq!(at("SELECT"), Some(Highlight::Keyword));
    assert_eq!(at("'a;b"), Some(Highlight::String));
    assert_eq!(at("-- end"), Some(Highlight::Comment));
    let words = Lang::Sql.keywords();
    assert!(
        ["select", "where", "join"]
            .iter()
            .all(|k| words.contains(k))
    );
}
