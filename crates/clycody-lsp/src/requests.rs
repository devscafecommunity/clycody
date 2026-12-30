//! Requests to a server: numbering, encoding and reply parsing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::client::parse_range;
use crate::{LspEvent, PositionEncoding, Range, char_to_col, path_to_uri, uri_to_path};

/// What to ask about a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestKind {
    /// Where the symbol is defined.
    Definition,
    /// Every use of the symbol, declaration included.
    References,
    /// Type and documentation.
    Hover,
}

impl RequestKind {
    /// LSP method and the server capability it needs.
    fn wire(self) -> (&'static str, &'static str) {
        match self {
            Self::Definition => ("textDocument/definition", "definitionProvider"),
            Self::References => ("textDocument/references", "referencesProvider"),
            Self::Hover => ("textDocument/hover", "hoverProvider"),
        }
    }
}

/// A question about one position of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Chosen by the caller and repeated in the reply.
    pub id: u64,
    /// Question.
    pub kind: RequestKind,
    /// File.
    pub path: PathBuf,
    /// Zero-based line.
    pub line: usize,
    /// Char column.
    pub col: usize,
    /// Text of the line, to convert `col` to the server's encoding.
    pub line_text: String,
}

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// File.
    pub path: PathBuf,
    /// Range, in the server's encoding.
    pub range: Range,
    /// Text of the first line as saved on disk.
    pub preview: Option<String>,
}

/// Successful reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Definition or reference locations; may be empty.
    Locations {
        /// Places found.
        locations: Vec<Location>,
        /// Encoding of the ranges.
        encoding: PositionEncoding,
    },
    /// Hover text, if there is any.
    Hover(Option<String>),
}

/// JSON-RPC ids below this are used by the session itself.
const FIRST_ID: i64 = 100;
/// JSON-RPC error: the server's state changed while it was working. Common
/// while it is still loading the project.
const CONTENT_MODIFIED: i64 = -32801;
/// Larger files get no preview.
const MAX_PREVIEW_FILE: u64 = 4 << 20;

/// Requests waiting for a reply.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    sent: HashMap<i64, (u64, RequestKind)>,
    count: i64,
}

impl Pending {
    /// Wire message for `req`, or why the server cannot answer it.
    pub(crate) fn encode(
        &mut self,
        req: &Request,
        capabilities: &Value,
        encoding: PositionEncoding,
    ) -> Result<Value, String> {
        let (method, capability) = req.kind.wire();
        // `true` or an options object; absent, `null` and `false` mean no.
        if matches!(capabilities[capability], Value::Null | Value::Bool(false)) {
            return Err("the language server does not support this".into());
        }
        let id = FIRST_ID + self.count;
        self.count += 1;
        self.sent.insert(id, (req.id, req.kind));
        let mut params = json!({
            "textDocument": { "uri": path_to_uri(&req.path) },
            "position": {
                "line": req.line,
                "character": char_to_col(&req.line_text, req.col, encoding),
            },
        });
        if req.kind == RequestKind::References {
            params["context"] = json!({ "includeDeclaration": true });
        }
        Ok(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }

    /// Event for a reply to one of our requests.
    pub(crate) fn resolve(&mut self, msg: &Value, encoding: PositionEncoding) -> Option<LspEvent> {
        let (id, kind) = self.sent.remove(&msg["id"].as_i64()?)?;
        let result = match msg.get("error") {
            Some(e) => Err(error_text(e)),
            None => Ok(parse_reply(kind, &msg["result"], encoding)),
        };
        Some(LspEvent::Response { id, result })
    }
}

fn error_text(error: &Value) -> String {
    if error["code"].as_i64() == Some(CONTENT_MODIFIED) {
        return "the language server is busy, try again".into();
    }
    error["message"]
        .as_str()
        .unwrap_or("the language server failed")
        .to_string()
}

fn parse_reply(kind: RequestKind, result: &Value, encoding: PositionEncoding) -> Reply {
    match kind {
        RequestKind::Hover => Reply::Hover(hover_text(&result["contents"])),
        RequestKind::Definition | RequestKind::References => Reply::Locations {
            locations: parse_locations(result),
            encoding,
        },
    }
}

/// `Location`, `Location[]` or `LocationLink[]`. Non-file URIs are skipped.
fn parse_locations(v: &Value) -> Vec<Location> {
    let items = match v {
        Value::Array(items) => items.as_slice(),
        other => std::slice::from_ref(other),
    };
    items
        .iter()
        .filter_map(|v| {
            let link = v.get("targetUri").is_some();
            let (uri, range) = if link {
                ("targetUri", "targetSelectionRange")
            } else {
                ("uri", "range")
            };
            Some(Location {
                path: uri_to_path(v[uri].as_str()?)?,
                range: parse_range(&v[range]),
                preview: None,
            })
        })
        .collect()
}

/// `MarkupContent`, `MarkedString` or `MarkedString[]` as text.
fn hover_text(contents: &Value) -> Option<String> {
    let text = match contents {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(hover_text)
            .collect::<Vec<_>>()
            .join("\n\n"),
        other => other["value"].as_str().unwrap_or_default().to_string(),
    };
    // Some servers send Markdown anyway; the popup shows plain text.
    let text: Vec<&str> = text.lines().filter(|l| !l.starts_with("```")).collect();
    let text = text.join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Fills in the previews, reading each file once. Blocking.
pub(crate) fn read_previews(locations: &mut [Location]) {
    let mut files: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for l in locations {
        let lines = files
            .entry(l.path.clone())
            .or_insert_with(|| read_lines(&l.path));
        l.preview = lines.get(l.range.start.line as usize).cloned();
    }
}

fn read_lines(path: &Path) -> Vec<String> {
    let readable =
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_PREVIEW_FILE);
    if !readable {
        return Vec::new();
    }
    let bytes = std::fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Position;

    fn request(kind: RequestKind) -> Request {
        Request {
            id: 7,
            kind,
            path: "/x.rs".into(),
            line: 2,
            col: 2,
            line_text: "a😀b".into(),
        }
    }

    #[test]
    fn positions_use_the_server_encoding() {
        let caps = json!({ "referencesProvider": {}, "hoverProvider": false });
        let mut p = Pending::default();
        let r = request(RequestKind::References);
        let m = p.encode(&r, &caps, PositionEncoding::Utf16).unwrap();
        assert_eq!(m["method"], "textDocument/references");
        assert_eq!(m["params"]["position"], json!({"line": 2, "character": 3}));
        assert_eq!(m["params"]["context"]["includeDeclaration"], true);
        let m2 = p.encode(&r, &caps, PositionEncoding::Utf32).unwrap();
        assert_eq!(m2["params"]["position"]["character"], 2);
        assert_ne!(m["id"], m2["id"]);
        for unsupported in [RequestKind::Hover, RequestKind::Definition] {
            let e = p.encode(&request(unsupported), &caps, PositionEncoding::Utf16);
            assert!(e.unwrap_err().contains("does not support"));
        }
    }

    #[test]
    fn replies_match_their_request_once() {
        let mut p = Pending::default();
        let caps = json!({ "hoverProvider": true });
        let enc = PositionEncoding::Utf16;
        let hover = request(RequestKind::Hover);
        let id = p.encode(&hover, &caps, enc).unwrap()["id"].clone();
        let reply = json!({ "id": id, "result": { "contents": "i32" } });
        assert_eq!(p.resolve(&json!({ "id": 5, "result": null }), enc), None);
        assert_eq!(
            p.resolve(&reply, enc),
            Some(LspEvent::Response {
                id: 7,
                result: Ok(Reply::Hover(Some("i32".into())))
            })
        );
        assert_eq!(p.resolve(&reply, enc), None);
        for (code, want) in [(-32801, "try again"), (-1, "boom")] {
            let id = p.encode(&hover, &caps, enc).unwrap()["id"].clone();
            let failed = json!({ "id": id, "error": { "code": code, "message": "boom" } });
            let Some(LspEvent::Response { result: Err(e), .. }) = p.resolve(&failed, enc) else {
                panic!("expected an error");
            };
            assert!(e.contains(want), "{e}");
        }
    }

    #[test]
    fn location_shapes() {
        let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":4}});
        let plain = json!({ "uri": "file:///a.rs", "range": range });
        let link = json!({ "targetUri": "file:///b.rs", "targetSelectionRange": range, "targetRange": {} });
        assert_eq!(parse_locations(&plain).len(), 1);
        let many = parse_locations(&json!([plain, link, { "uri": "jdt://x", "range": range }]));
        assert_eq!(many.len(), 2, "only files can be opened");
        assert_eq!(many[1].path, Path::new("/b.rs"));
        let start = Position {
            line: 1,
            character: 2,
        };
        assert_eq!(many[1].range.start, start);
        assert!(parse_locations(&Value::Null).is_empty());
    }

    #[test]
    fn hover_shapes() {
        let text = |v: Value| hover_text(&v);
        assert_eq!(text(json!("x")).as_deref(), Some("x"));
        assert_eq!(
            text(json!({"kind":"plaintext","value":" x\ny \n"})).as_deref(),
            Some("x\ny")
        );
        assert_eq!(
            text(json!([{"language":"rust","value":"fn a()"}, "", "docs"])).as_deref(),
            Some("fn a()\n\ndocs")
        );
        assert_eq!(
            text(json!({"kind":"markdown","value":"```rust\nfn a()\n```\ndocs"})).as_deref(),
            Some("fn a()\ndocs")
        );
        assert_eq!(text(Value::Null), None);
        assert_eq!(text(json!({"value":"  "})), None);
    }

    #[test]
    fn previews_come_from_disk() {
        let file = std::env::temp_dir().join(format!("clycody-preview-{}", std::process::id()));
        std::fs::write(&file, "one\r\ntwo\n").unwrap();
        let at = |path: &Path, line| Location {
            path: path.into(),
            range: Range {
                start: Position { line, character: 0 },
                ..Default::default()
            },
            preview: None,
        };
        let mut l = [
            at(&file, 0),
            at(&file, 1),
            at(&file, 9),
            at(Path::new("/"), 0),
        ];
        read_previews(&mut l);
        let got: Vec<_> = l.iter().map(|l| l.preview.as_deref()).collect();
        assert_eq!(got, [Some("one"), Some("two"), None, None]);
        let _ = std::fs::remove_file(file);
    }
}
