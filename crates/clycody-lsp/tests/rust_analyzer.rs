//! Integration test against a real rust-analyzer. Ignored by default (CI has
//! no server); run with `cargo test -p clycody-lsp -- --ignored`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use clycody_lsp::{LspCommand, LspEvent, LspManager, Reply, Request, RequestKind, Severity};

#[test]
#[ignore = "needs rust-analyzer on PATH"]
fn rust_analyzer_reports_a_type_error() {
    let dir = std::env::temp_dir().join(format!("clycody-ra-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"ra_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let text = "fn main() {\n    let x: i32 = \"not a number\";\n    println!(\"{x}\");\n}\n";
    let file = dir.join("src/main.rs");
    std::fs::write(&file, text).unwrap();

    let (tx, rx) = mpsc::channel();
    let mut m = LspManager::new(&dir, move |ev| {
        let _ = tx.send(ev);
    })
    .unwrap();
    m.send(
        "rust",
        LspCommand::DidOpen {
            path: file.clone(),
            language_id: "rust".into(),
            version: 1,
            text: text.into(),
        },
    );

    let deadline = Instant::now() + Duration::from_secs(180);
    let mut ready = false;
    let mut found = None;
    while Instant::now() < deadline && found.is_none() {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(LspEvent::Ready { server, .. }) => {
                eprintln!("ready: {server}");
                ready = true;
            }
            Ok(LspEvent::Diagnostics {
                path, diagnostics, ..
            }) if path.ends_with("src/main.rs") => {
                if let Some(d) = diagnostics
                    .into_iter()
                    .find(|d| d.severity == Severity::Error)
                {
                    found = Some(d);
                }
            }
            Ok(LspEvent::Unavailable { error, .. }) => panic!("rust-analyzer unavailable: {error}"),
            Ok(other) => eprintln!("{other:?}"),
            Err(_) => {}
        }
    }
    m.shutdown(Duration::from_secs(2));
    assert!(ready, "server never initialized");
    let d = found.expect("no error diagnostic within the timeout");
    eprintln!("diagnostic: {d:?}");
    assert_eq!(d.range.start.line, 1);
    assert!(
        d.message.to_lowercase().contains("mismatch") || d.message.contains("expected"),
        "{}",
        d.message
    );
}

#[test]
#[ignore = "needs rust-analyzer on PATH"]
fn rust_analyzer_answers_navigation_requests() {
    let dir = std::env::temp_dir().join(format!("clycody-ra-nav-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"ra_nav\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/util.rs"),
        "/// Doubles a number.\npub fn double(n: i32) -> i32 {\n    n * 2\n}\n",
    )
    .unwrap();
    // The emoji checks the column conversion.
    let line = "    let _ = (\"😀\", util::double(2));";
    let text = format!("mod util;\nfn main() {{\n{line}\n}}\n");
    let file = dir.join("src/main.rs");
    std::fs::write(&file, &text).unwrap();

    let (tx, rx) = mpsc::channel();
    let mut m = LspManager::new(&dir, move |ev| {
        let _ = tx.send(ev);
    })
    .unwrap();
    m.send(
        "rust",
        LspCommand::DidOpen {
            path: file.clone(),
            language_id: "rust".into(),
            version: 1,
            text,
        },
    );
    let col = line.chars().take_while(|c| *c != 'd').count() + 1;
    let mut id = 0;
    // The server answers with nothing (or an error) until it has indexed.
    let mut ask = |kind, col: usize, accept: &dyn Fn(&Reply) -> bool| -> Reply {
        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline {
            id += 1;
            m.send(
                "rust",
                LspCommand::Request(Request {
                    id,
                    kind,
                    path: file.clone(),
                    line: 2,
                    col,
                    line_text: line.into(),
                }),
            );
            loop {
                match rx.recv_timeout(Duration::from_secs(30)).expect("a reply") {
                    LspEvent::Response { result: Ok(r), .. } if accept(&r) => return r,
                    LspEvent::Response { .. } => break,
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        panic!("no useful answer to {kind:?}");
    };
    let at_least = |n: usize| move |r: &Reply| matches!(r, Reply::Locations { locations, .. } if locations.len() >= n);

    let Reply::Locations { locations, .. } = ask(RequestKind::Definition, col, &at_least(1)) else {
        unreachable!()
    };
    assert!(locations[0].path.ends_with("src/util.rs"));
    assert_eq!(locations[0].range.start.line, 1);

    let Reply::Locations { locations, .. } = ask(RequestKind::References, col, &at_least(2)) else {
        unreachable!()
    };
    let previews: Vec<_> = locations.iter().filter_map(|l| l.preview.clone()).collect();
    assert!(previews.iter().any(|p| p == line), "{previews:?}");

    let hover = ask(RequestKind::Hover, col, &|r| {
        matches!(r, Reply::Hover(Some(_)))
    });
    let Reply::Hover(Some(text)) = hover else {
        unreachable!()
    };
    assert!(text.contains("Doubles a number"), "{text}");

    // Right after `util::`, as if `:` had just been typed.
    let kind = RequestKind::Completion { trigger: Some(':') };
    let has_double = |r: &Reply| matches!(r, Reply::Completion { items, .. } if items.iter().any(|i| i.label.starts_with("double")));
    let Reply::Completion { items, .. } = ask(kind, col - 1, &has_double) else {
        unreachable!()
    };
    let double = items
        .iter()
        .find(|i| i.label.starts_with("double"))
        .unwrap();
    eprintln!("completion: {} items, {double:?}", items.len());
    assert_eq!(clycody_lsp::completion_kind_tag(double.kind), "fn");
    assert!(
        double.insert_text.starts_with("double"),
        "{}",
        double.insert_text
    );
    assert!(
        !double.insert_text.contains('$'),
        "no snippet syntax: {}",
        double.insert_text
    );
    m.shutdown(Duration::from_secs(2));
}
