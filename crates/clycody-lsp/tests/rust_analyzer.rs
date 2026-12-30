//! Integration test against a real rust-analyzer. Ignored by default (CI has
//! no server); run with `cargo test -p clycody-lsp -- --ignored`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use clycody_lsp::{LspCommand, LspEvent, LspManager, Severity};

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
