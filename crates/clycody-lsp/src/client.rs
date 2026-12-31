//! One language-server session, generic over its transport.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::requests::{Pending, Reply, read_previews};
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
/// Server messages buffered while the session is busy.
const INCOMING: usize = 64;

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
                "publishDiagnostics": { "versionSupport": true, "relatedInformation": false },
                "definition": { "linkSupport": false },
                "references": {},
                "hover": { "contentFormat": ["plaintext"] },
                "completion": {
                    "completionItem": {
                        "snippetSupport": false,
                        "labelDetailsSupport": true,
                        "insertReplaceSupport": true,
                        "documentationFormat": ["plaintext"]
                    },
                    "contextSupport": true
                }
            },
            "workspace": { "configuration": true, "workspaceFolders": true }
        }
    })
}

/// Single-char completion triggers, or `None` if the server cannot complete.
fn completion_triggers(caps: &Value) -> Option<Vec<char>> {
    let provider = &caps["completionProvider"];
    if matches!(provider, Value::Null | Value::Bool(false)) {
        return None;
    }
    let triggers = provider["triggerCharacters"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    Some(
        triggers
            .iter()
            .filter_map(|t| {
                let mut chars = t.as_str()?.chars();
                let c = chars.next()?;
                chars.next().is_none().then_some(c)
            })
            .collect(),
    )
}

fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// What the server told us at startup, plus the requests in flight.
#[derive(Default)]
struct Session {
    encoding: PositionEncoding,
    capabilities: Value,
    pending: Pending,
}

impl Session {
    /// Sends `cmd`; a request the server cannot answer is refused right away.
    async fn forward<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        cmd: &LspCommand,
        emit: &Emit,
    ) -> std::io::Result<()> {
        match self.message(cmd) {
            Ok(msg) => write_message(writer, &msg).await,
            Err(refused) => {
                emit(refused);
                Ok(())
            }
        }
    }

    fn message(&mut self, cmd: &LspCommand) -> Result<Value, LspEvent> {
        Ok(match cmd {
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
            LspCommand::Request(req) => self
                .pending
                .encode(req, &self.capabilities, self.encoding)
                .map_err(|e| LspEvent::Response {
                    id: req.id,
                    result: Err(e),
                })?,
        })
    }
}

fn parse_position(v: &Value) -> Position {
    Position {
        line: v["line"].as_u64().unwrap_or(0) as u32,
        character: v["character"].as_u64().unwrap_or(0) as u32,
    }
}

pub(crate) fn parse_range(v: &Value) -> Range {
    Range {
        start: parse_position(&v["start"]),
        end: parse_position(&v["end"]),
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
        range: parse_range(&v["range"]),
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

/// Emits a response. Location previews are read from disk first, on a
/// blocking thread so the session keeps going.
fn deliver(mut event: LspEvent, emit: &Emit) {
    let emit = emit.clone();
    tokio::task::spawn_blocking(move || {
        if let LspEvent::Response {
            result: Ok(Reply::Locations { locations, .. }),
            ..
        } = &mut event
        {
            read_previews(locations);
        }
        emit(event);
    });
}

/// Runs a session until shutdown, EOF or a transport error. Returns whether
/// the server ever finished initializing (the caller reports the exit).
pub async fn run<R, W>(
    mut reader: R,
    writer: W,
    root: &Path,
    language_id: String,
    server_name: String,
    rx: mpsc::Receiver<ClientMsg>,
    emit: Emit,
) -> bool
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (tx, incoming) = mpsc::channel(INCOMING);
    // Reading has its own future because `read_message` is not cancel-safe:
    // dropping it midway to send a command would lose bytes.
    let read = async move {
        while let Ok(Some(msg)) = read_message(&mut reader).await {
            if tx.send(msg).await.is_err() {
                break;
            }
        }
        drop(tx);
        std::future::pending::<()>().await;
    };
    tokio::select! {
        ready = drive(incoming, writer, root, language_id, server_name, rx, emit) => ready,
        () = read => unreachable!("never completes"),
    }
}

/// Session logic: handles server messages and forwards commands.
async fn drive<W: AsyncWrite + Unpin>(
    mut incoming: mpsc::Receiver<Value>,
    mut writer: W,
    root: &Path,
    language_id: String,
    server_name: String,
    mut rx: mpsc::Receiver<ClientMsg>,
    emit: Emit,
) -> bool {
    let init = json!({ "jsonrpc": "2.0", "id": INIT_ID, "method": "initialize", "params": initialize_params(root) });
    if write_message(&mut writer, &init).await.is_err() {
        return false;
    }
    let mut ready = false;
    let mut session = Session::default();
    let mut queued: VecDeque<LspCommand> = VecDeque::new();
    let mut progress: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        tokio::select! {
            msg = incoming.recv() => {
                let Some(msg) = msg else { break };
                if msg.get("method").is_some() && msg.get("id").is_some() {
                    if write_message(&mut writer, &reply_to_server_request(&msg)).await.is_err() {
                        break;
                    }
                    continue;
                }
                if msg["id"].as_i64() == Some(INIT_ID) {
                    let caps = &msg["result"]["capabilities"];
                    session.capabilities = caps.clone();
                    session.encoding = caps["positionEncoding"].as_str().map_or(PositionEncoding::Utf16, PositionEncoding::from_wire);
                    let name = msg["result"]["serverInfo"]["name"].as_str().map_or(server_name.clone(), str::to_string);
                    if write_message(&mut writer, &notification("initialized", json!({}))).await.is_err() {
                        break;
                    }
                    ready = true;
                    let completion_triggers = completion_triggers(caps);
                    emit(LspEvent::Ready { language_id: language_id.clone(), server: name, encoding: session.encoding, completion_triggers });
                    while let Some(cmd) = queued.pop_front() {
                        if session.forward(&mut writer, &cmd, &emit).await.is_err() {
                            break;
                        }
                    }
                    continue;
                }
                if let Some(event) = session.pending.resolve(&msg, session.encoding) {
                    deliver(event, &emit);
                    continue;
                }
                match msg["method"].as_str() {
                    Some("textDocument/publishDiagnostics") => {
                        let p = &msg["params"];
                        let Some(path) = p["uri"].as_str().and_then(uri_to_path) else { continue };
                        let diagnostics = p["diagnostics"].as_array().map(|a| a.iter().map(parse_diagnostic).collect()).unwrap_or_default();
                        let version = p["version"].as_i64().map(|v| v as i32);
                        emit(LspEvent::Diagnostics { path, version, diagnostics, encoding: session.encoding });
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
                    if session.forward(&mut writer, &c, &emit).await.is_err() {
                        break;
                    }
                }
                Some(ClientMsg::Command(c)) => queued.push_back(c),
                Some(ClientMsg::Shutdown) | None => {
                    let req = json!({ "jsonrpc": "2.0", "id": SHUTDOWN_ID, "method": "shutdown" });
                    if write_message(&mut writer, &req).await.is_ok() {
                        let wait = async {
                            while let Some(m) = incoming.recv().await {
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
    use crate::{Request, RequestKind};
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
                        "capabilities":{"positionEncoding":"utf-32","referencesProvider":true,"completionProvider":{"triggerCharacters":[".","::",":"]}},"serverInfo":{"name":"fake-ls"}}});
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
                "textDocument/references" => {
                    let uri = &msg["params"]["textDocument"]["uri"];
                    let resp = json!({"jsonrpc":"2.0","id":msg["id"],"result":[{"uri":uri,
                        "range":{"start":{"line":0,"character":3},"end":{"line":0,"character":4}}}]});
                    write_message(&mut w, &resp).await.unwrap();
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
        // Also queued: one the server answers and one it does not support.
        for (id, kind) in [(41, RequestKind::References), (42, RequestKind::Hover)] {
            tx.send(ClientMsg::Command(LspCommand::Request(Request {
                id,
                kind,
                path: path.clone(),
                line: 0,
                col: 3,
                line_text: "fn x() {}".into(),
            })))
            .await
            .unwrap();
        }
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
        // Wait for both diagnostics and both responses before shutting down.
        for _ in 0..200 {
            let n = events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, LspEvent::Diagnostics { .. } | LspEvent::Response { .. }))
                .count();
            if n >= 4 {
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
                encoding: PositionEncoding::Utf32,
                completion_triggers: Some(vec!['.', ':']),
            }
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LspEvent::Status { message, .. } if message == "Indexing"))
        );
        let response = |want: u64| {
            events.iter().find_map(|e| match e {
                LspEvent::Response { id, result } if *id == want => Some(result.clone()),
                _ => None,
            })
        };
        assert!(
            matches!(response(41), Some(Ok(Reply::Locations { locations, encoding: PositionEncoding::Utf32 }))
                if locations.len() == 1 && locations[0].path == path)
        );
        assert!(matches!(response(42), Some(Err(e)) if e.contains("does not support")));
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
                "textDocument/references",
                "textDocument/didChange",
                "textDocument/didSave",
                "textDocument/didClose",
                "shutdown",
                "exit"
            ]
        );
    }

    #[tokio::test]
    async fn sending_does_not_corrupt_a_half_received_message() {
        use tokio::io::AsyncWriteExt;
        let (client_side, server_side) = duplex(1 << 16);
        let (sr, mut sw) = tokio::io::split(server_side);
        let mut sr = BufReader::new(sr);
        let (etx, mut erx) = mpsc::unbounded_channel();
        let (tx, rx) = mpsc::channel(4);
        let (r, w) = tokio::io::split(client_side);
        let session = tokio::spawn(async move {
            let emit: Emit = Arc::new(move |e| {
                let _ = etx.send(e);
            });
            let root = Path::new("/");
            run(
                BufReader::new(r),
                w,
                root,
                "rust".into(),
                "x".into(),
                rx,
                emit,
            )
            .await
        });
        let init = read_message(&mut sr).await.unwrap().unwrap();
        let reply = json!({"jsonrpc":"2.0","id":init["id"],"result":{"capabilities":{}}});
        write_message(&mut sw, &reply).await.unwrap();
        read_message(&mut sr).await.unwrap();
        assert!(matches!(erx.recv().await, Some(LspEvent::Ready { .. })));

        let body = json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
            "params":{"uri":"file:///x.rs","diagnostics":[]}})
        .to_string();
        let wire = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let (first, rest) = wire.split_at(wire.len() / 2);
        sw.write_all(first.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let save = LspCommand::DidSave {
            path: "/x.rs".into(),
        };
        tx.send(ClientMsg::Command(save)).await.unwrap();
        read_message(&mut sr).await.unwrap();
        sw.write_all(rest.as_bytes()).await.unwrap();
        let got = tokio::time::timeout(Duration::from_secs(2), erx.recv()).await;
        assert!(
            matches!(got, Ok(Some(LspEvent::Diagnostics { .. }))),
            "{got:?}"
        );
        drop((tx, sw, sr));
        assert!(session.await.unwrap());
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
