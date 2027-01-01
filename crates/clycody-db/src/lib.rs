//! Databases: MySQL (and MariaDB), PostgreSQL and SQLite. Every call blocks,
//! so it belongs on a worker thread.
//!
//! Connections are not encrypted, so only databases that listen on this
//! machine are accepted; others are reached through an SSH tunnel.

mod engine;
mod sql;
mod target;

pub use engine::Db;
pub use sql::{dangerous, statement_at};
pub use target::{Engine, Target};

/// Rows read at a time.
pub const PAGE: usize = 200;
/// Rows read of a query.
pub const MAX_ROWS: usize = 1000;

/// A table or view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    /// Schema (in MySQL, the database); empty in SQLite.
    pub schema: String,
    /// Name.
    pub name: String,
    /// It is a view.
    pub view: bool,
}

/// What a server or file has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    /// Schemas (in MySQL, databases), also those without tables. SQLite has
    /// one without a name.
    pub schemas: Vec<String>,
    /// Tables and views, by schema and name.
    pub tables: Vec<Table>,
}

/// A value, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// No value.
    Null,
    /// Its text.
    Text(String),
    /// Bytes that are no text: a description.
    Binary(String),
}

impl Cell {
    fn bytes(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => Self::Text(text),
            Ok(text) => Self::Binary(format!("<{} bytes>", text.len())),
            Err(e) => Self::Binary(format!("<{} bytes>", e.as_bytes().len())),
        }
    }
}

/// Rows of a table or a query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grid {
    /// Column names.
    pub columns: Vec<String>,
    /// Values.
    pub rows: Vec<Vec<Cell>>,
    /// Columns that tell rows apart (the primary key), by index. Without
    /// them rows cannot be changed.
    pub key: Vec<usize>,
    /// There are more rows.
    pub more: bool,
}

/// What a statement did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It gave rows.
    Rows(Grid),
    /// It changed this many.
    Changed(u64),
}

/// Why something failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The password is missing or wrong.
    Password(String),
    /// Anything else.
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Password(e) | Self::Other(e)) = self;
        f.write_str(e)
    }
}

impl From<String> for Error {
    fn from(e: String) -> Self {
        Self::Other(e)
    }
}
