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
    /// Suggestions for the word being typed.
    Completion {
        /// Server trigger character just typed; `None` when invoked by hand
        /// or while typing a word.
        trigger: Option<char>,
    },
    /// The whole document laid out again.
    Formatting {
        /// Columns of a step of indentation.
        tab_size: u32,
        /// Indent with spaces.
        spaces: bool,
    },
}

impl RequestKind {
    /// LSP method and the server capability it needs.
    fn wire(self) -> (&'static str, &'static str) {
        match self {
            Self::Definition => ("textDocument/definition", "definitionProvider"),
            Self::References => ("textDocument/references", "referencesProvider"),
            Self::Hover => ("textDocument/hover", "hoverProvider"),
            Self::Completion { .. } => ("textDocument/completion", "completionProvider"),
            Self::Formatting { .. } => ("textDocument/formatting", "documentFormattingProvider"),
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
    /// Completion suggestions.
    Completion {
        /// Suggestions, in server order (at most [`MAX_COMPLETIONS`]).
        items: Vec<CompletionItem>,
        /// The server wants to be asked again as the word grows.
        incomplete: bool,
        /// Encoding of the edit ranges.
        encoding: PositionEncoding,
    },
    /// Edits that format the document, all relative to its text as it was.
    Edits {
        /// Range and new text of each.
        edits: Vec<(Range, String)>,
        /// Encoding of the ranges.
        encoding: PositionEncoding,
    },
}

/// Most suggestions kept from one reply.
pub const MAX_COMPLETIONS: usize = 2000;

/// A completion suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompletionItem {
    /// Text shown in the list.
    pub label: String,
    /// LSP `CompletionItemKind` (0 when absent).
    pub kind: u8,
    /// Signature or type, shown dimmed.
    pub detail: Option<String>,
    /// Text matched against what was typed.
    pub filter_text: String,
    /// Server ordering key.
    pub sort_text: String,
    /// The server's pick for this position.
    pub preselect: bool,
    /// Text inserted (snippet placeholders already removed).
    pub insert_text: String,
    /// Range replaced by `insert_text`, in the server's encoding; `None`
    /// replaces the word before the cursor.
    pub range: Option<Range>,
    /// Further edits elsewhere (for example an import).
    pub additional_edits: Vec<(Range, String)>,
}

/// Short tag for a `CompletionItemKind`.
pub fn completion_kind_tag(kind: u8) -> &'static str {
    match kind {
        2 => "meth",
        3 => "fn",
        4 => "new",
        5 => "fld",
        6 => "var",
        7 => "cls",
        8 => "intf",
        9 => "mod",
        10 => "prop",
        11 => "unit",
        12 => "val",
        13 => "enum",
        14 => "kw",
        15 => "snip",
        16 => "clr",
        17 => "file",
        18 => "ref",
        19 => "dir",
        20 => "memb",
        21 => "const",
        22 => "strc",
        23 => "evnt",
        24 => "op",
        25 => "type",
        _ => "",
    }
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
        match req.kind {
            RequestKind::References => {
                params["context"] = json!({ "includeDeclaration": true });
            }
            RequestKind::Completion { trigger: Some(c) } => {
                params["context"] = json!({ "triggerKind": 2, "triggerCharacter": c.to_string() });
            }
            RequestKind::Completion { trigger: None } => {
                params["context"] = json!({ "triggerKind": 1 });
            }
            RequestKind::Formatting { tab_size, spaces } => {
                if let Some(p) = params.as_object_mut() {
                    p.remove("position");
                }
                params["options"] = json!({ "tabSize": tab_size, "insertSpaces": spaces });
            }
            _ => {}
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
        RequestKind::Completion { .. } => {
            let (items, incomplete) = match result {
                Value::Array(items) => (items.as_slice(), false),
                list => (
                    list["items"].as_array().map_or(&[][..], Vec::as_slice),
                    list["isIncomplete"].as_bool().unwrap_or(false),
                ),
            };
            Reply::Completion {
                items: items
                    .iter()
                    .take(MAX_COMPLETIONS)
                    .filter_map(parse_completion)
                    .collect(),
                incomplete,
                encoding,
            }
        }
        RequestKind::Formatting { .. } => Reply::Edits {
            edits: parse_edits(result),
            encoding,
        },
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

/// `TextEdit[]` or `null`.
fn parse_edits(v: &Value) -> Vec<(Range, String)> {
    let edit = |e: &Value| Some((parse_range(&e["range"]), e["newText"].as_str()?.to_string()));
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(edit)
        .collect()
}

fn parse_completion(v: &Value) -> Option<CompletionItem> {
    let label = v["label"].as_str()?.to_string();
    let text = |key: &str| v[key].as_str().map(str::to_string);
    let snippet = v["insertTextFormat"].as_u64() == Some(2);
    let edit = &v["textEdit"];
    // `TextEdit` or `InsertReplaceEdit` (insert range, like most editors).
    let range = match (edit.get("range"), edit.get("insert")) {
        (Some(r), _) | (None, Some(r)) => Some(parse_range(r)),
        _ => None,
    };
    let raw = edit["newText"]
        .as_str()
        .map(str::to_string)
        .or_else(|| text("insertText"))
        .unwrap_or_else(|| label.clone());
    let insert_text = if snippet { snippet_text(&raw) } else { raw };
    let detail = text("detail")
        .or_else(|| {
            v["labelDetails"]["detail"]
                .as_str()
                .map(|s| s.trim().to_string())
        })
        .or_else(|| {
            v["labelDetails"]["description"]
                .as_str()
                .map(str::to_string)
        })
        .filter(|d| !d.is_empty());
    let additional_edits = parse_edits(&v["additionalTextEdits"]);
    Some(CompletionItem {
        kind: v["kind"]
            .as_u64()
            .and_then(|k| u8::try_from(k).ok())
            .unwrap_or(0),
        detail,
        filter_text: text("filterText").unwrap_or_else(|| label.clone()),
        sort_text: text("sortText").unwrap_or_else(|| label.clone()),
        preselect: v["preselect"].as_bool().unwrap_or(false),
        insert_text,
        range,
        additional_edits,
        label,
    })
}

/// Snippet syntax reduced to plain text: `$1`/`$0` dropped, `${1:x}` and
/// `${1|a,b|}` replaced by their default, `\$` unescaped.
pub(crate) fn snippet_text(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' if i + 1 < chars.len() => {
                out.push(chars[i + 1]);
                i += 2;
            }
            '$' if chars.get(i + 1).is_some_and(char::is_ascii_digit) => {
                i += 1;
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            '$' if chars.get(i + 1) == Some(&'{') => {
                // Find the matching brace, honouring nesting.
                let mut depth = 0;
                let mut j = i + 1;
                while j < chars.len() {
                    match chars[j] {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let inner: String = chars[i + 2..j.min(chars.len())].iter().collect();
                let body = inner.trim_start_matches(|c: char| c.is_ascii_digit());
                if let Some(default) = body.strip_prefix(':') {
                    out.push_str(&snippet_text(default));
                } else if let Some(choices) = body.strip_prefix('|') {
                    out.push_str(choices.split([',', '|']).next().unwrap_or_default());
                }
                i = j + 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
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
    fn formatting() {
        let caps = json!({ "documentFormattingProvider": true });
        let enc = PositionEncoding::Utf16;
        let mut p = Pending::default();
        let kind = RequestKind::Formatting {
            tab_size: 2,
            spaces: true,
        };
        let m = p.encode(&request(kind), &caps, enc).unwrap();
        assert_eq!(m["params"]["options"]["tabSize"], 2);
        let at = |c: u32| json!({ "line": 0, "character": c });
        let edit = json!({ "range": { "start": at(1), "end": at(2) }, "newText": "x" });
        for (result, n) in [(json!([edit]), 1), (Value::Null, 0)] {
            let id = p.encode(&request(kind), &caps, enc).unwrap()["id"].clone();
            let event = p.resolve(&json!({ "id": id, "result": result }), enc);
            let Some(LspEvent::Response { result, .. }) = event else {
                panic!("expected a response");
            };
            let Ok(Reply::Edits { edits, .. }) = result else {
                panic!("expected edits");
            };
            assert_eq!(edits.len(), n);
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
    fn completion_requests_and_replies() {
        let caps = json!({ "completionProvider": { "triggerCharacters": ["."] } });
        let mut p = Pending::default();
        let enc = PositionEncoding::Utf16;
        let mut r = request(RequestKind::Completion { trigger: Some('.') });
        let m = p.encode(&r, &caps, enc).unwrap();
        assert_eq!(m["method"], "textDocument/completion");
        assert_eq!(
            m["params"]["context"],
            json!({"triggerKind": 2, "triggerCharacter": "."})
        );
        r.kind = RequestKind::Completion { trigger: None };
        let m = p.encode(&r, &caps, enc).unwrap();
        assert_eq!(m["params"]["context"], json!({"triggerKind": 1}));
        let range = json!({"start":{"line":0,"character":4},"end":{"line":0,"character":6}});
        let list = json!({ "id": m["id"], "result": { "isIncomplete": true, "items": [
            { "label": "push", "kind": 2, "detail": "fn(&mut self, T)", "sortText": "1",
              "textEdit": { "range": range, "newText": "push(${1:value})$0" }, "insertTextFormat": 2,
              "additionalTextEdits": [{ "range": range, "newText": "use x;\n" }] },
            { "label": "len", "labelDetails": { "detail": " -> usize" }, "preselect": true },
            { "label": "pop", "textEdit": { "insert": range, "replace": range, "newText": "pop" } },
            { "kind": 3 }
        ]}});
        let Some(LspEvent::Response {
            result: Ok(Reply::Completion {
                items, incomplete, ..
            }),
            ..
        }) = p.resolve(&list, enc)
        else {
            panic!("expected completions");
        };
        assert!(incomplete);
        assert_eq!(items.len(), 3, "items without a label are skipped");
        assert_eq!(items[0].insert_text, "push(value)");
        assert_eq!(items[0].range.unwrap().start.character, 4);
        assert_eq!(items[0].additional_edits.len(), 1);
        assert_eq!(completion_kind_tag(items[0].kind), "meth");
        assert_eq!(
            (items[1].detail.as_deref(), items[1].preselect),
            (Some("-> usize"), true)
        );
        assert_eq!(
            (items[1].insert_text.as_str(), items[1].filter_text.as_str()),
            ("len", "len")
        );
        assert!(
            items[2].range.is_some(),
            "insert-replace edits use the insert range"
        );
        // A bare array is a complete list.
        let id = p.encode(&r, &caps, enc).unwrap()["id"].clone();
        let Some(LspEvent::Response {
            result: Ok(Reply::Completion {
                items, incomplete, ..
            }),
            ..
        }) = p.resolve(&json!({ "id": id, "result": [{ "label": "a" }] }), enc)
        else {
            panic!("expected completions");
        };
        assert_eq!((items.len(), incomplete), (1, false));
    }

    #[test]
    fn snippets_become_plain_text() {
        assert_eq!(snippet_text("foo($1, $2)$0"), "foo(, )");
        assert_eq!(snippet_text("${1:a} ${2:${3:b}c}"), "a bc");
        assert_eq!(snippet_text("${1|one,two|}"), "one");
        assert_eq!(snippet_text("cost \\$5 ${0}"), "cost $5 ");
        assert_eq!(snippet_text("${1:unclosed"), "unclosed");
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
