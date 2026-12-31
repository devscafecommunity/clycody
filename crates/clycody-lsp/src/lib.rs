//! clycody-lsp: an async Language Server Protocol client.
//!
//! - [`transport`]: `Content-Length` framed JSON-RPC over any async stream.
//! - [`client`]: one server session (initialize, document sync, diagnostics,
//!   replies to server requests, shutdown), generic over the transport so tests
//!   run against an in-process fake server.
//! - [`requests`]: questions about a position (definition, references, hover).
//! - [`manager`]: owns a tokio runtime and starts one server per language on
//!   first use. Events are delivered through a callback, so the UI thread
//!   never blocks on I/O.
//!
//! The crate exposes its own small types instead of LSP wire types; positions
//! keep the server's encoding and are converted with [`col_to_char`].

pub mod client;
pub mod manager;
pub mod requests;
pub mod transport;

use std::path::{Path, PathBuf};

pub use manager::LspManager;
pub use requests::{
    CompletionItem, Location, MAX_COMPLETIONS, Reply, Request, RequestKind, completion_kind_tag,
};

/// How `Position::character` counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PositionEncoding {
    /// UTF-16 code units (the LSP default).
    #[default]
    Utf16,
    /// Unicode scalar values — the same unit as clycody's char indices.
    Utf32,
    /// Bytes.
    Utf8,
}

impl PositionEncoding {
    fn from_wire(s: &str) -> Self {
        match s {
            "utf-32" => Self::Utf32,
            "utf-8" => Self::Utf8,
            _ => Self::Utf16,
        }
    }
}

/// Zero-based line and column (column in the server's encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position {
    /// Line.
    pub line: u32,
    /// Column.
    pub character: u32,
}

/// Half-open range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Range {
    /// Start.
    pub start: Position,
    /// End.
    pub end: Position,
}

/// Diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Error.
    Error,
    /// Warning.
    Warning,
    /// Information.
    Info,
    /// Hint.
    Hint,
}

/// A diagnostic as published by a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Range in the document.
    pub range: Range,
    /// Severity (servers that omit it get `Error`).
    pub severity: Severity,
    /// Message (first line is the summary).
    pub message: String,
    /// Producer, e.g. `rustc` or `clippy`.
    pub source: Option<String>,
    /// Diagnostic code, e.g. `E0308`.
    pub code: Option<String>,
}

/// Messages to a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspCommand {
    /// A document was opened.
    DidOpen {
        /// File.
        path: PathBuf,
        /// LSP language id (`rust`, `python`…).
        language_id: String,
        /// Document version.
        version: i32,
        /// Full text.
        text: String,
    },
    /// Full-text change.
    DidChange {
        /// File.
        path: PathBuf,
        /// New version.
        version: i32,
        /// Full text.
        text: String,
    },
    /// The document was written to disk.
    DidSave {
        /// File.
        path: PathBuf,
    },
    /// The document was closed.
    DidClose {
        /// File.
        path: PathBuf,
    },
    /// Ask about a position. Always answered by [`LspEvent::Response`] while
    /// the server lives.
    Request(Request),
}

/// Messages from servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspEvent {
    /// Server initialized.
    Ready {
        /// Language id the server handles.
        language_id: String,
        /// Server name (from `serverInfo`, else the command).
        server: String,
        /// Negotiated position encoding.
        encoding: PositionEncoding,
        /// Characters that should open completion (e.g. `.`), if the
        /// server completes at all.
        completion_triggers: Option<Vec<char>>,
    },
    /// Diagnostics for one file (replaces earlier ones).
    Diagnostics {
        /// File.
        path: PathBuf,
        /// Document version they refer to, if the server says.
        version: Option<i32>,
        /// Diagnostics.
        diagnostics: Vec<Diagnostic>,
        /// Encoding of `character` offsets.
        encoding: PositionEncoding,
    },
    /// Reply to an [`LspCommand::Request`].
    Response {
        /// [`Request::id`].
        id: u64,
        /// Reply, or a message explaining the failure.
        result: Result<Reply, String>,
    },
    /// Progress or log text worth showing in the status bar.
    Status {
        /// Language id.
        language_id: String,
        /// Message.
        message: String,
    },
    /// The server binary could not be started.
    Unavailable {
        /// Language id.
        language_id: String,
        /// Command that failed.
        command: String,
        /// Reason.
        error: String,
    },
    /// The server exited.
    Exited {
        /// Language id.
        language_id: String,
        /// Last stderr lines when it died before initializing.
        error: Option<String>,
    },
}

/// How to start a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Executable.
    pub command: String,
    /// Arguments.
    pub args: Vec<String>,
}

/// Built-in server for an LSP language id.
pub fn default_server(language_id: &str) -> Option<ServerConfig> {
    let (cmd, args): (&str, &[&str]) = match language_id {
        "rust" => ("rust-analyzer", &[]),
        "python" => ("pyright-langserver", &["--stdio"]),
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" => {
            ("typescript-language-server", &["--stdio"])
        }
        "json" => ("vscode-json-language-server", &["--stdio"]),
        "toml" => ("taplo", &["lsp", "stdio"]),
        "shellscript" => ("bash-language-server", &["start"]),
        _ => return None,
    };
    Some(ServerConfig {
        command: cmd.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
    })
}

/// Every server group, as returned by [`server_key`].
pub const SERVER_KEYS: &[&str] = &[
    "rust",
    "python",
    "typescript",
    "json",
    "toml",
    "shellscript",
];

/// Server group for a language id: JS and TS share one server.
pub fn server_key(language_id: &str) -> &str {
    match language_id {
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" => "typescript",
        other => other,
    }
}

/// `file://` URI for an absolute path (percent-encoding reserved bytes).
pub fn path_to_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Path of a `file://` URI.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    // Windows: file:///C:/x -> C:/x
    let s = if s.len() > 2 && s.as_bytes()[2] == b':' && s.starts_with('/') {
        s[1..].to_string()
    } else {
        s
    };
    Some(PathBuf::from(s))
}

/// Column in `enc` units of char column `col` in `line`: the inverse of
/// [`col_to_char`].
pub fn char_to_col(line: &str, col: usize, enc: PositionEncoding) -> u32 {
    let units = |c: char| match enc {
        PositionEncoding::Utf32 => 1,
        PositionEncoding::Utf8 => c.len_utf8(),
        PositionEncoding::Utf16 => c.len_utf16(),
    };
    line.chars().take(col).map(units).sum::<usize>() as u32
}

/// Char column of `col` (in `enc` units) within `line`, clamped to the line.
pub fn col_to_char(line: &str, col: u32, enc: PositionEncoding) -> usize {
    let col = col as usize;
    match enc {
        PositionEncoding::Utf32 => col.min(line.chars().count()),
        PositionEncoding::Utf8 => {
            let mut n = 0;
            for (i, (b, _)) in line.char_indices().enumerate() {
                if b >= col {
                    return i;
                }
                n = i + 1;
            }
            n
        }
        PositionEncoding::Utf16 => {
            let mut units = 0;
            for (i, c) in line.chars().enumerate() {
                if units >= col {
                    return i;
                }
                units += c.len_utf16();
            }
            line.chars().count()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_roundtrip() {
        let p = Path::new("/home/me/my proj/ç.rs");
        let uri = path_to_uri(p);
        assert_eq!(uri, "file:///home/me/my%20proj/%C3%A7.rs");
        assert_eq!(uri_to_path(&uri).unwrap(), p);
        assert_eq!(
            uri_to_path("file:///C:/x/y.rs").unwrap(),
            PathBuf::from("C:/x/y.rs")
        );
        assert!(uri_to_path("https://x").is_none());
        assert!(uri_to_path("file:///bad%zz").is_none());
        assert_eq!(path_to_uri(Path::new("rel/x")), "file:///rel/x");
    }

    #[test]
    fn column_conversion() {
        let line = "a😀b é";
        assert_eq!(
            col_to_char(line, 3, PositionEncoding::Utf16),
            2,
            "emoji is 2 UTF-16 units"
        );
        assert_eq!(col_to_char(line, 3, PositionEncoding::Utf32), 3);
        assert_eq!(
            col_to_char(line, 5, PositionEncoding::Utf8),
            2,
            "emoji is 4 bytes"
        );
        for enc in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            for col in 0..=5 {
                assert_eq!(col_to_char(line, char_to_col(line, col, enc), enc), col);
            }
        }
        assert_eq!(col_to_char(line, 99, PositionEncoding::Utf16), 5);
        assert_eq!(col_to_char(line, 99, PositionEncoding::Utf32), 5);
        assert_eq!(col_to_char(line, 99, PositionEncoding::Utf8), 5);
        assert_eq!(
            PositionEncoding::from_wire("utf-32"),
            PositionEncoding::Utf32
        );
        assert_eq!(PositionEncoding::from_wire("utf-8"), PositionEncoding::Utf8);
        assert_eq!(PositionEncoding::from_wire("x"), PositionEncoding::Utf16);
    }

    #[test]
    fn server_table() {
        assert_eq!(default_server("rust").unwrap().command, "rust-analyzer");
        assert_eq!(default_server("toml").unwrap().args, vec!["lsp", "stdio"]);
        for id in [
            "python",
            "javascript",
            "typescriptreact",
            "json",
            "shellscript",
        ] {
            assert!(default_server(id).is_some(), "{id}");
        }
        assert!(default_server("cobol").is_none());
        assert_eq!(server_key("javascriptreact"), "typescript");
        assert_eq!(server_key("rust"), "rust");
        for key in SERVER_KEYS {
            assert!(default_server(key).is_some(), "{key}");
            assert_eq!(server_key(key), *key);
        }
    }
}
