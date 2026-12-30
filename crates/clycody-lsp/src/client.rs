//! One language-server session, generic over its transport.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::transport::{read_message, write_message};
use crate::{
    Diagnostic, LspCommand, LspEvent, Position, PositionEncoding, Range, Severity, path_to_uri,
    uri_to_path,
};

/// Callback receiving server events (called from the I/O runtime).
pub type Emit = std::sync::Arc<dyn Fn(LspEvent) + Send + Sync>;

/// Messages driving a session.
#[derive(Debug)]
pub enum ClientMsg {
    /// Forward a document command.
    Command(LspCommand),
    /// `shutdown` + `exit`, then stop.
    Shutdown,
}

const INIT_ID: i64 = 1;
const SHUTDOWN_ID: i64 = 2;

fn initialize_params(root: &Path) -> Value {
    let uri = path_to_uri(root);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "clycody", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": uri,
        "workspaceFolders": [{ "uri": uri, "name": name }],
        "capabilities": {
            "general": { "positionEncodings": ["utf-32", "utf-16"] },
            "window": { "workDoneProgress": true },
            "textDocument": {
                "synchronization": { "didSave": true, "dynamicRegistration": false },
                "publishDiagnostics": { "versionSupport": true, "relatedInformation": false }
            },
            "workspace": { "configuration": true, "workspaceFolders": true }
        }
    })
}

fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

fn command_message(cmd: &LspCommand) -> Value {
    match cmd {
        LspCommand::DidOpen {
            path,
            language_id,
            version,
            text,
        } => notification(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": path_to_uri(path), "languageId": language_id, "version": version, "text": text } }),
        ),
        LspCommand::DidChange {
            path,
            version,
            text,
        } => notification(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": path_to_uri(path), "version": version }, "contentChanges": [{ "text": text }] }),
        ),
        LspCommand::DidSave { path } => notification(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": path_to_uri(path) } }),
        ),
        LspCommand::DidClose { path } => notification(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": path_to_uri(path) } }),
        ),
    }
}

fn parse_position(v: &Value) -> Position {
    Position {
        line: v["line"].as_u64().unwrap_or(0) as u32,
        character: v["character"].as_u64().unwrap_or(0) as u32,
    }
}

/// Parses a `Diagnostic` JSON object.
pub fn parse_diagnostic(v: &Value) -> Diagnostic {
    let severity = match v["severity"].as_u64() {
        Some(2) => Severity::Warning,
        Some(3) => Severity::Info,
        Some(4) => Severity::Hint,
        _ => Severity::Error,
    };
    let code = match &v["code"] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    Diagnostic {
        range: Range {
            start: parse_position(&v["range"]["start"]),
            end: parse_position(&v["range"]["end"]),
        },
        severity,
        message: v["message"].as_str().unwrap_or_default().to_string(),
        source: v["source"].as_str().map(str::to_string),
        code,
    }
}

/// Reply to a request the server sent us (we support none beyond no-ops).
fn reply_to_server_request(msg: &Value) -> Value {
    let result = match msg["method"].as_str() {
        // One `null` per requested item: "use your defaults".
        Some("workspace/configuration") => {
            Value::Array(vec![
                Value::Null;
                msg["params"]["items"].as_array().map_or(0, Vec::len)
            ])
        }
        Some("workspace/workspaceFolders") => Value::Null,
        _ => Value::Null,
    };
    json!({ "jsonrpc": "2.0", "id": msg["id"].clone(), "result": result })
}

/// Runs a session until shutdown, EOF or a transport error. Returns whether
/// the server ever finished initializing (the caller reports the exit).
pub async fn run<R, W>(
    mut reader: R,
    mut writer: W,
    root: &Path,
    language_id: String,
    server_name: String,
    mut rx: mpsc::Receiver<ClientMsg>,
    emit: Emit,
) -> bool
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let init = json!({ "jsonrpc": "2.0", "id": INIT_ID, "method": "initialize", "params": initialize_params(root) });
    if write_message(&mut writer, &init).await.is_err() {
        return false;
    }
    let mut ready = false;
    let mut encoding = PositionEncoding::Utf16;
    let mut queued: VecDeque<LspCommand> = VecDeque::new();
    let mut progress: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        tokio::select! {
            msg = read_message(&mut reader) => {
                let Ok(Some(msg)) = msg else { break };
                if msg.get("method").is_some() && msg.get("id").is_some() {
                    if write_message(&mut writer, &reply_to_server_request(&msg)).await.is_err() {
                        break;
                    }
                    continue;
                }
                if msg["id"].as_i64() == Some(INIT_ID) {
                    let caps = &msg["result"]["capabilities"];
                    encoding = caps["positionEncoding"].as_str().map_or(PositionEncoding::Utf16, PositionEncoding::from_wire);
                    let name = msg["result"]["serverInfo"]["name"].as_str().map_or(server_name.clone(), str::to_string);
                    if write_message(&mut writer, &notification("initialized", json!({}))).await.is_err() {
                        break;
                    }
                    ready = true;
                    emit(LspEvent::Ready { language_id: language_id.clone(), server: name, encoding });
                    while let Some(cmd) = queued.pop_front() {
                        if write_message(&mut writer, &command_message(&cmd)).await.is_err() {
                            break;
                        }
                    }
                    continue;
                }
                match msg["method"].as_str() {
                    Some("textDocument/publishDiagnostics") => {
                        let p = &msg["params"];
                        let Some(path) = p["uri"].as_str().and_then(uri_to_path) else { continue };
                        let diagnostics = p["diagnostics"].as_array().map(|a| a.iter().map(parse_diagnostic).collect()).unwrap_or_default();
                        let version = p["version"].as_i64().map(|v| v as i32);
                        emit(LspEvent::Diagnostics { path, version, diagnostics, encoding });
                    }
                    Some("$/progress") => {
                        let token = msg["params"]["token"].to_string();
                        let v = &msg["params"]["value"];
                        let text = match v["kind"].as_str() {
                            Some("begin") => {
                                let title = v["title"].as_str().unwrap_or("Working").to_string();
                                progress.insert(token, title.clone());
                                Some(title)
                            }
                            Some("report") => progress.get(&token).map(|t| match v["percentage"].as_u64() {
                                Some(p) => format!("{t} {p}%"),
                                None => t.clone(),
                            }),
                            Some("end") => {
                                progress.remove(&token);
                                // Empty = idle; still-running work keeps the bar busy.
                                Some(progress.values().next().cloned().unwrap_or_default())
                            }
                            _ => None,
                        };
                        if let Some(message) = text {
                            emit(LspEvent::Status { language_id: language_id.clone(), message });
                        }
                    }
                    _ => {}
                }
            }
            cmd = rx.recv() => match cmd {
                Some(ClientMsg::Command(c)) if ready => {
                    if write_message(&mut writer, &command_message(&c)).await.is_err() {
                        break;
                    }
                }
                Some(ClientMsg::Command(c)) => queued.push_back(c),
                Some(ClientMsg::Shutdown) | None => {
                    let req = json!({ "jsonrpc": "2.0", "id": SHUTDOWN_ID, "method": "shutdown" });
                    if write_message(&mut writer, &req).await.is_ok() {
                        let wait = async {
                            while let Ok(Some(m)) = read_message(&mut reader).await {
                                if m["id"].as_i64() == Some(SHUTDOWN_ID) {
                                    break;
                                }
                            }
                        };
                        let _ = tokio::time::timeout(Duration::from_millis(500), wait).await;
                        let _ = write_message(&mut writer, &notification("exit", Value::Null)).await;
                    }
                    break;
                }
            }
        }
    }
    ready
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use tokio::io::{BufReader, duplex};

    /// In-process fake server: answers initialize (utf-32), publishes one
    /// diagnostic per didOpen/didChange, asks for configuration once, and
    /// acknowledges shutdown.
    async fn fake_server(stream: tokio::io::DuplexStream, log: Arc<Mutex<Vec<String>>>) {
        let (r, mut w) = tokio::io::split(stream);
        let mut r = BufReader::new(r);
        while let Ok(Some(msg)) = read_message(&mut r).await {
            let method = msg["method"].as_str().unwrap_or("<response>").to_string();
            log.lock().unwrap().push(method.clone());
            match method.as_str() {
                "initialize" => {
                    assert_eq!(
                        msg["params"]["capabilities"]["general"]["positionEncodings"][0],
                        "utf-32"
                    );
                    let resp = json!({"jsonrpc":"2.0","id":msg["id"],"result":{
                        "capabilities":{"positionEncoding":"utf-32"},"serverInfo":{"name":"fake-ls"}}});
                    write_message(&mut w, &resp).await.unwrap();
                    let req = json!({"jsonrpc":"2.0","id":"cfg","method":"workspace/configuration","params":{"items":[{},{}]}});
                    write_message(&mut w, &req).await.unwrap();
                    for value in [
                        json!({"kind":"begin","title":"Indexing"}),
                        json!({"kind":"report","message":"/very/long/path","percentage":40}),
                        json!({"kind":"report","message":"no pct"}),
                        json!({"kind":"end"}),
                    ] {
                        let prog = json!({"jsonrpc":"2.0","method":"$/progress","params":{"token":"t","value":value}});
                        write_message(&mut w, &prog).await.unwrap();
                    }
                }
                "textDocument/didOpen" | "textDocument/didChange" => {
                    let td = &msg["params"]["textDocument"];
                    let diag = json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
                        "uri": td["uri"], "version": td["version"],
                        "diagnostics":[{"range":{"start":{"line":0,"character":3},"end":{"line":0,"character":7}},
                            "severity":2,"message":"unused","source":"rustc","code":"W1"}]}});
                    write_message(&mut w, &diag).await.unwrap();
                }
                "shutdown" => {
                    write_message(
                        &mut w,
                        &json!({"jsonrpc":"2.0","id":msg["id"],"result":null}),
                    )
                    .await
                    .unwrap();
                }
                "exit" => break,
                _ => {}
            }
        }
    }

    #[tokio::test]
    async fn session_lifecycle_against_fake_server() {
        let (client_side, server_side) = duplex(1 << 16);
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = tokio::spawn(fake_server(server_side, log.clone()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: Emit = Arc::new(move |e| sink.lock().unwrap().push(e));
        let (tx, rx) = mpsc::channel(16);
        // Queued before initialization completes: must be flushed after `initialized`.
        let path = PathBuf::from("/tmp/x.rs");
        tx.send(ClientMsg::Command(LspCommand::DidOpen {
            path: path.clone(),
            language_id: "rust".into(),
            version: 1,
            text: "fn x() {}".into(),
        }))
        .await
        .unwrap();
        let (r, w) = tokio::io::split(client_side);
        let session = tokio::spawn(run(
            BufReader::new(r),
            w,
            Path::new("/tmp"),
            "rust".into(),
            "fake".into(),
            rx,
            emit,
        ));
        tx.send(ClientMsg::Command(LspCommand::DidChange {
            path: path.clone(),
            version: 2,
            text: "fn y() {}".into(),
        }))
        .await
        .unwrap();
        tx.send(ClientMsg::Command(LspCommand::DidSave {
            path: path.clone(),
        }))
        .await
        .unwrap();
        tx.send(ClientMsg::Command(LspCommand::DidClose {
            path: path.clone(),
        }))
        .await
        .unwrap();
        // Wait for both diagnostics before shutting down.
        for _ in 0..200 {
            let n = events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, LspEvent::Diagnostics { .. }))
                .count();
            if n >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tx.send(ClientMsg::Shutdown).await.unwrap();
        assert!(session.await.unwrap(), "session reached ready");
        server.await.unwrap();

        let events = events.lock().unwrap().clone();
        assert_eq!(
            events[0],
            LspEvent::Ready {
                language_id: "rust".into(),
                server: "fake-ls".into(),
                encoding: PositionEncoding::Utf32
            }
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LspEvent::Status { message, .. } if message == "Indexing"))
        );
        let diags: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                LspEvent::Diagnostics {
                    path: p,
                    version,
                    diagnostics,
                    encoding,
                } => {
                    assert_eq!(p, &path);
                    assert_eq!(*encoding, PositionEncoding::Utf32);
                    Some((*version, diagnostics.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            diags.iter().map(|d| d.0).collect::<Vec<_>>(),
            vec![Some(1), Some(2)]
        );
        let d = &diags[0].1[0];
        assert_eq!(
            (d.severity, d.message.as_str(), d.code.as_deref()),
            (Severity::Warning, "unused", Some("W1"))
        );
        assert_eq!(d.range.start.character, 3);
        assert!(
            !events.iter().any(|e| matches!(e, LspEvent::Exited { .. })),
            "the manager reports exits"
        );
        let log = log.lock().unwrap().clone();
        // Our reply to `workspace/configuration` may interleave anywhere after `initialized`.
        assert!(log.iter().any(|m| m == "<response>"));
        let ordered: Vec<&str> = log
            .iter()
            .map(String::as_str)
            .filter(|m| *m != "<response>")
            .collect();
        assert_eq!(
            ordered,
            vec![
                "initialize",
                "initialized",
                "textDocument/didOpen",
                "textDocument/didChange",
                "textDocument/didSave",
                "textDocument/didClose",
                "shutdown",
                "exit"
            ]
        );
    }

    #[test]
    fn diagnostic_parsing_defaults() {
        let d = parse_diagnostic(
            &json!({"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":4}},"message":"m","code":42}),
        );
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.code.as_deref(), Some("42"));
        assert_eq!(d.source, None);
        for (n, s) in [(3, Severity::Info), (4, Severity::Hint)] {
            assert_eq!(parse_diagnostic(&json!({"severity": n})).severity, s);
        }
        let r = reply_to_server_request(&json!({"id": 7, "method": "client/registerCapability"}));
        assert_eq!(r["id"], 7);
        assert!(r["result"].is_null());
        let r = reply_to_server_request(&json!({"id": 8, "method": "workspace/workspaceFolders"}));
        assert!(r["result"].is_null());
    }

    #[tokio::test]
    async fn eof_before_initialize_is_not_ready() {
        let (client_side, server_side) = duplex(1024);
        drop(server_side);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let (_tx, rx) = mpsc::channel(1);
        let (r, w) = tokio::io::split(client_side);
        let ready = run(
            BufReader::new(r),
            w,
            Path::new("/"),
            "rust".into(),
            "x".into(),
            rx,
            Arc::new(move |e| sink.lock().unwrap().push(e)),
        )
        .await;
        assert!(!ready);
        assert!(events.lock().unwrap().is_empty());
    }
}
