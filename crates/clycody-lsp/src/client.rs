//! One language-server session, generic over its transport.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::requests::{Pending, Reply, read_previews};
use crate::servers::{needs_pull, server_settings};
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

/// Which server a session is with.
#[derive(Debug, Clone)]
pub struct Target {
    /// Workspace folder.
    pub root: PathBuf,
    /// Server group; names the session in events.
    pub id: String,
    /// Shown until the server says its name.
    pub name: String,
    /// `initializationOptions`.
    pub options: Value,
}

/// Messages for a session. What was queued before a server got ready is
/// still here for the next one if it never does.
#[derive(Debug)]
pub struct Inbox {
    rx: mpsc::Receiver<ClientMsg>,
    queued: VecDeque<LspCommand>,
}

impl From<mpsc::Receiver<ClientMsg>> for Inbox {
    fn from(rx: mpsc::Receiver<ClientMsg>) -> Self {
        Self {
            rx,
            queued: VecDeque::new(),
        }
    }
}

const INIT_ID: i64 = 1;
const SHUTDOWN_ID: i64 = 2;
/// Server messages buffered while the session is busy.
const INCOMING: usize = 64;

fn initialize_params(root: &Path, options: &Value) -> Value {
    let uri = path_to_uri(root);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "clycody", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": uri,
        "initializationOptions": options,
        "workspaceFolders": [{ "uri": uri, "name": name }],
        "capabilities": {
            "general": { "positionEncodings": ["utf-32", "utf-16"] },
            "window": { "workDoneProgress": true },
            "textDocument": {
                "synchronization": { "didSave": true, "dynamicRegistration": false },
                "publishDiagnostics": { "versionSupport": true, "relatedInformation": false },
                "definition": { "linkSupport": false },
                "references": {},
                "formatting": {},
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
    pulls: Option<Pulls>,
}

/// Diagnostics asked for, with a server that does not send them by itself.
#[derive(Default)]
struct Pulls {
    last: u64,
    /// Open files and the newest question about each.
    open: BTreeMap<PathBuf, u64>,
}

impl Pulls {
    /// Questions to send after `cmd`. An edit can change what is wrong in
    /// any open file.
    fn after(&mut self, cmd: &LspCommand) -> Vec<Value> {
        match cmd {
            LspCommand::DidOpen { path, .. } => {
                self.open.insert(path.clone(), 0);
            }
            LspCommand::DidClose { path } => {
                self.open.remove(path);
                return Vec::new();
            }
            LspCommand::DidChange { .. } | LspCommand::DidSave { .. } => {}
            LspCommand::Request(_) => return Vec::new(),
        }
        let last = &mut self.last;
        let ask = |(path, id): (&PathBuf, &mut u64)| {
            *last += 1;
            *id = *last;
            json!({ "jsonrpc": "2.0", "id": format!("pull-{id}"), "method": "textDocument/diagnostic",
                "params": { "textDocument": { "uri": path_to_uri(path) } } })
        };
        self.open.iter_mut().map(ask).collect()
    }

    /// The answer in `msg`, unless a newer question is on its way.
    fn resolve(
        &self,
        msg: &Value,
        server_id: &str,
        encoding: PositionEncoding,
    ) -> Option<LspEvent> {
        let id: u64 = msg["id"].as_str()?.strip_prefix("pull-")?.parse().ok()?;
        let (path, _) = self.open.iter().find(|(_, newest)| **newest == id)?;
        let items = msg["result"]["items"].as_array()?;
        Some(LspEvent::Diagnostics {
            server_id: server_id.into(),
            path: path.clone(),
            version: None,
            diagnostics: items.iter().map(parse_diagnostic).collect(),
            encoding,
        })
    }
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
            Ok(msg) => {
                write_message(writer, &msg).await?;
                let pulls = self.pulls.as_mut().map(|p| p.after(cmd));
                for ask in pulls.into_iter().flatten() {
                    write_message(writer, &ask).await?;
                }
                Ok(())
            }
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
/// `settings` holds what the server may ask for, by section.
fn reply_to_server_request(msg: &Value, settings: &Value) -> Value {
    let result = match msg["method"].as_str() {
        // One answer per item; `null` means "use your defaults".
        Some("workspace/configuration") => {
            let items = msg["params"]["items"].as_array();
            let section = |i: &Value| match i["section"].as_str() {
                // "" asks for everything.
                Some(section) if !section.is_empty() => settings[section].clone(),
                _ => settings.clone(),
            };
            items.into_iter().flatten().map(section).collect()
        }
        // May it run the project's ESLint? The user turned it on: 4 is yes.
        Some("eslint/confirmESLintExecution") => json!(4),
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

/// Runs a session until shutdown, EOF or a transport error. Fails, with the
/// server's reason if it gave one, when the server never got ready.
pub async fn run<R, W>(
    mut reader: R,
    writer: W,
    target: &Target,
    inbox: &mut Inbox,
    emit: Emit,
) -> Result<(), String>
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
        ended = drive(incoming, writer, target, inbox, emit) => ended,
        () = read => unreachable!("never completes"),
    }
}

/// Session logic: handles server messages and forwards commands.
async fn drive<W: AsyncWrite + Unpin>(
    mut incoming: mpsc::Receiver<Value>,
    mut writer: W,
    target: &Target,
    inbox: &mut Inbox,
    emit: Emit,
) -> Result<(), String> {
    let (root, id) = (&target.root, &target.id);
    let init = json!({ "jsonrpc": "2.0", "id": INIT_ID, "method": "initialize", "params": initialize_params(root, &target.options) });
    if write_message(&mut writer, &init).await.is_err() {
        return Err(String::new());
    }
    let mut ready = false;
    let mut session = Session::default();
    let settings = server_settings(id, &path_to_uri(root));
    session.pulls = needs_pull(&target.name).then(Pulls::default);
    let mut progress: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        tokio::select! {
            msg = incoming.recv() => {
                let Some(msg) = msg else { break };
                // Its server runs, but the project has no ESLint to run.
                if msg["method"] == "eslint/noLibrary" {
                    let error = "not installed in the project".into();
                    emit(LspEvent::Unavailable { server_id: id.clone(), command: "eslint".into(), error });
                }
                if msg.get("method").is_some() && msg.get("id").is_some() {
                    if write_message(&mut writer, &reply_to_server_request(&msg, &settings)).await.is_err() {
                        break;
                    }
                    continue;
                }
                if msg["id"].as_i64() == Some(INIT_ID) {
                    if let Some(reason) = msg["error"]["message"].as_str() {
                        return Err(reason.to_string());
                    }
                    let caps = &msg["result"]["capabilities"];
                    session.capabilities = caps.clone();
                    session.encoding = caps["positionEncoding"].as_str().map_or(PositionEncoding::Utf16, PositionEncoding::from_wire);
                    let name = msg["result"]["serverInfo"]["name"].as_str().map_or(target.name.clone(), str::to_string);
                    if write_message(&mut writer, &notification("initialized", json!({}))).await.is_err() {
                        break;
                    }
                    ready = true;
                    let completion_triggers = completion_triggers(caps);
                    emit(LspEvent::Ready { server_id: id.clone(), server: name, encoding: session.encoding, completion_triggers });
                    while let Some(cmd) = inbox.queued.pop_front() {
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
                let pulled = session.pulls.as_ref();
                if let Some(event) = pulled.and_then(|p| p.resolve(&msg, id, session.encoding)) {
                    emit(event);
                    continue;
                }
                match msg["method"].as_str() {
                    Some("textDocument/publishDiagnostics") => {
                        let p = &msg["params"];
                        let Some(path) = p["uri"].as_str().and_then(uri_to_path) else { continue };
                        let diagnostics = p["diagnostics"].as_array().map(|a| a.iter().map(parse_diagnostic).collect()).unwrap_or_default();
                        let version = p["version"].as_i64().map(|v| v as i32);
                        emit(LspEvent::Diagnostics { server_id: id.clone(), path, version, diagnostics, encoding: session.encoding });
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
                            emit(LspEvent::Status { server_id: id.clone(), message });
                        }
                    }
                    _ => {}
                }
            }
            cmd = inbox.rx.recv() => match cmd {
                Some(ClientMsg::Command(c)) if ready => {
                    if session.forward(&mut writer, &c, &emit).await.is_err() {
                        break;
                    }
                }
                Some(ClientMsg::Command(c)) => inbox.queued.push_back(c),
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
                    return Ok(());
                }
            }
        }
    }
    if ready { Ok(()) } else { Err(String::new()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Request, RequestKind};
    use std::sync::{Arc, Mutex};
    use tokio::io::{BufReader, duplex};

    fn target(root: &str) -> Target {
        Target {
            root: root.into(),
            id: "rust".into(),
            name: "fake".into(),
            options: Value::Null,
        }
    }

    #[test]
    fn configuration_requests_get_one_answer_per_item() {
        let ask = json!({"id": 1, "method": "workspace/configuration",
            "params": {"items": [{"section": "css"}, {"section": "other"}]}});
        let r = reply_to_server_request(&ask, &server_settings("css", ""));
        assert_eq!(r["result"], json!([{}, null]));
        let r = reply_to_server_request(&ask, &server_settings("rust", ""));
        assert_eq!(r["result"], json!([null, null]));
    }

    #[test]
    fn pulled_diagnostics_follow_every_open_file() {
        let open = |path: &str| LspCommand::DidOpen {
            path: path.into(),
            language_id: "typescript".into(),
            version: 1,
            text: String::new(),
        };
        let answer = |ask: &Value| json!({"id": ask["id"], "result": {"kind": "full", "items": [{"message": "m"}]}});
        let mut p = Pulls::default();
        let first = p.after(&open("/a.ts"));
        assert_eq!(first[0]["params"]["textDocument"]["uri"], "file:///a.ts");
        let both = p.after(&open("/b.ts"));
        assert_eq!(both.len(), 2);
        let got = |p: &Pulls, ask| p.resolve(&answer(ask), "typescript", PositionEncoding::Utf16);
        assert!(got(&p, &first[0]).is_none(), "a newer one was asked");
        assert!(
            matches!(got(&p, &both[1]), Some(LspEvent::Diagnostics { path, diagnostics, .. })
            if path == Path::new("/b.ts") && diagnostics[0].message == "m")
        );
        let failed = json!({"id": both[0]["id"], "error": {"code": -32802}});
        assert!(
            p.resolve(&failed, "typescript", PositionEncoding::Utf16)
                .is_none()
        );
        assert!(
            p.after(&LspCommand::DidClose {
                path: "/b.ts".into()
            })
            .is_empty()
        );
        let save = LspCommand::DidSave {
            path: "/a.ts".into(),
        };
        assert_eq!(p.after(&save).len(), 1);
    }

    #[tokio::test]
    async fn a_refused_start_keeps_what_was_queued() {
        let (client_side, server_side) = duplex(1 << 16);
        let (tx, rx) = mpsc::channel(4);
        let path = PathBuf::from("/x.rs");
        let close = LspCommand::DidClose { path };
        tx.send(ClientMsg::Command(close.clone())).await.unwrap();
        let server = tokio::spawn(async move {
            let (r, mut w) = tokio::io::split(server_side);
            let init = read_message(&mut BufReader::new(r)).await.unwrap().unwrap();
            // Time for the client to read its queue.
            tokio::time::sleep(Duration::from_millis(30)).await;
            let no = json!({"jsonrpc":"2.0","id":init["id"],"error":{"code":-32603,"message":"no tsserver"}});
            write_message(&mut w, &no).await.unwrap();
        });
        let (r, w) = tokio::io::split(client_side);
        let mut inbox = Inbox::from(rx);
        let emit: Emit = Arc::new(|e| panic!("{e:?}"));
        let ended = run(BufReader::new(r), w, &target("/"), &mut inbox, emit).await;
        assert_eq!(ended, Err("no tsserver".into()));
        assert_eq!(inbox.queued, [close]);
        server.await.unwrap();
    }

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
        let session = tokio::spawn(async move {
            let mut inbox = Inbox::from(rx);
            run(BufReader::new(r), w, &target("/tmp"), &mut inbox, emit).await
        });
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
        assert_eq!(session.await.unwrap(), Ok(()), "session reached ready");
        server.await.unwrap();

        let events = events.lock().unwrap().clone();
        assert_eq!(
            events[0],
            LspEvent::Ready {
                server_id: "rust".into(),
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
                    server_id: _,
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
            let mut inbox = Inbox::from(rx);
            run(BufReader::new(r), w, &target("/"), &mut inbox, emit).await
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
        assert_eq!(session.await.unwrap(), Ok(()));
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
        let r = reply_to_server_request(
            &json!({"id": 7, "method": "client/registerCapability"}),
            &Value::Null,
        );
        assert_eq!(r["id"], 7);
        assert!(r["result"].is_null());
        let r = reply_to_server_request(
            &json!({"id": 8, "method": "workspace/workspaceFolders"}),
            &Value::Null,
        );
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
        let emit: Emit = Arc::new(move |e| sink.lock().unwrap().push(e));
        let mut inbox = Inbox::from(rx);
        let ended = run(BufReader::new(r), w, &target("/"), &mut inbox, emit).await;
        assert!(ended.is_err());
        assert!(events.lock().unwrap().is_empty());
    }
}
