//! Talking to each kind of database.

use std::time::Duration;

use mysql::prelude::Queryable;
use postgres::{NoTls, SimpleQueryMessage};
use rusqlite::OpenFlags;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::types::ValueRef;

use crate::sql::{name, reads, value};
use crate::{Catalog, Cell, Engine, Error, Grid, MAX_ROWS, Outcome, PAGE, Table, Target};

const TIMEOUT: Duration = Duration::from_secs(5);

enum Conn {
    My(Box<mysql::Conn>),
    Pg(Box<postgres::Client>),
    Lite(rusqlite::Connection),
}

/// An open connection.
pub struct Db {
    engine: Engine,
    conn: Conn,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db").field("engine", &self.engine).finish()
    }
}

/// What came out of a statement.
#[derive(Default)]
struct Raw {
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
    changed: u64,
}

fn my_error(e: mysql::Error) -> Error {
    match e {
        // Access denied.
        mysql::Error::MySqlError(e) if matches!(e.code, 1045 | 1698) => Error::Password(e.message),
        mysql::Error::MySqlError(e) => Error::Other(e.message),
        e => Error::Other(e.to_string()),
    }
}

fn pg_error(e: &postgres::Error) -> Error {
    let Some(db) = e.as_db_error() else {
        let why = std::error::Error::source(e).map(|w| format!(": {w}"));
        let text = format!("{e}{}", why.unwrap_or_default());
        return match text.contains("password") {
            true => Error::Password(text),
            false => Error::Other(text),
        };
    };
    let mut text = db.message().to_string();
    for more in [db.detail(), db.hint()].into_iter().flatten() {
        text.push_str(&format!(" · {more}"));
    }
    match db.code().code().starts_with("28") {
        true => Error::Password(text),
        false => Error::Other(text),
    }
}

fn lite_error(e: rusqlite::Error) -> Error {
    Error::Other(e.to_string())
}

impl Conn {
    /// Runs statements; of several, the last one with rows counts.
    fn run(&mut self, sql: &str, max: usize) -> Result<Raw, Error> {
        match self {
            Self::My(c) => run_my(c, sql, max).map_err(my_error),
            Self::Pg(c) => run_pg(c, sql, max).map_err(|e| pg_error(&e)),
            Self::Lite(c) => run_lite(c, sql, max).map_err(lite_error),
        }
    }
}

fn run_my(c: &mut mysql::Conn, sql: &str, max: usize) -> Result<Raw, mysql::Error> {
    let mut raw = Raw::default();
    let mut result = c.query_iter(sql)?;
    while let Some(set) = result.iter() {
        raw.changed += set.affected_rows();
        let columns: Vec<String> = {
            let all = set.columns();
            all.as_ref()
                .iter()
                .map(|c| c.name_str().into_owned())
                .collect()
        };
        if columns.is_empty() {
            continue;
        }
        raw.columns = columns;
        raw.rows.clear();
        for row in set {
            let row = row?;
            if raw.rows.len() < max {
                let cell = |v: mysql::Value| match v {
                    mysql::Value::NULL => Cell::Null,
                    mysql::Value::Bytes(b) => Cell::bytes(b),
                    other => Cell::Text(other.as_sql(true)),
                };
                raw.rows.push(row.unwrap().into_iter().map(cell).collect());
            }
        }
    }
    Ok(raw)
}

fn run_pg(c: &mut postgres::Client, sql: &str, max: usize) -> Result<Raw, postgres::Error> {
    // Otherwise the whole table would be read into memory.
    let cursor = reads(sql);
    let messages = if cursor {
        let sql = sql.trim().trim_end_matches(';');
        // FETCH takes 32 bits.
        let max = max.min(1_000_000);
        let all = format!(
            "BEGIN; DECLARE clycody NO SCROLL CURSOR FOR {sql}\n; FETCH {max} FROM clycody; COMMIT"
        );
        let result = c.simple_query(&all);
        if result.is_err() {
            let _ = c.simple_query("ROLLBACK");
        }
        result?
    } else {
        c.simple_query(sql)?
    };
    let mut raw = Raw::default();
    for m in messages {
        match m {
            SimpleQueryMessage::RowDescription(columns) => {
                raw.columns = columns.iter().map(|c| c.name().to_string()).collect();
                raw.rows.clear();
            }
            SimpleQueryMessage::Row(row) if raw.rows.len() < max => {
                let cell = |i| match row.get(i) {
                    Some(text) => Cell::Text(text.to_string()),
                    None => Cell::Null,
                };
                raw.rows.push((0..row.len()).map(cell).collect());
            }
            SimpleQueryMessage::CommandComplete(n) => raw.changed += n,
            _ => {}
        }
    }
    Ok(raw)
}

fn run_lite(c: &rusqlite::Connection, sql: &str, max: usize) -> Result<Raw, rusqlite::Error> {
    let mut raw = Raw::default();
    let before = c.total_changes();
    let mut batch = rusqlite::Batch::new(c, sql);
    while let Some(mut statement) = batch.next()? {
        let n = statement.column_count();
        if n == 0 {
            statement.execute([])?;
            continue;
        }
        raw.columns = statement
            .column_names()
            .iter()
            .map(ToString::to_string)
            .collect();
        raw.rows.clear();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if raw.rows.len() == max {
                break;
            }
            let cell = |i| {
                Ok(match row.get_ref(i)? {
                    ValueRef::Null => Cell::Null,
                    ValueRef::Integer(n) => Cell::Text(n.to_string()),
                    ValueRef::Real(x) => Cell::Text(x.to_string()),
                    ValueRef::Text(t) => Cell::bytes(t.to_vec()),
                    ValueRef::Blob(b) => Cell::Binary(format!("<{} bytes>", b.len())),
                })
            };
            let cells: Result<_, rusqlite::Error> = (0..n).map(cell).collect();
            raw.rows.push(cells?);
        }
    }
    raw.changed = c.total_changes() - before;
    Ok(raw)
}

/// Text of a cell; empty for the others.
fn text(cell: Option<&Cell>) -> &str {
    match cell {
        Some(Cell::Text(t)) => t,
        _ => "",
    }
}

impl Db {
    /// Connects.
    pub fn connect(to: &Target, password: Option<&str>) -> Result<Self, Error> {
        let conn = match to.engine {
            Engine::MySql => {
                let database = Some(to.database.as_str()).filter(|d| !d.is_empty());
                let opts = mysql::OptsBuilder::new()
                    .ip_or_hostname(Some("127.0.0.1"))
                    .tcp_port(to.port)
                    .prefer_socket(false)
                    .user(Some(to.user.as_str()))
                    .pass(password)
                    .db_name(database)
                    .tcp_connect_timeout(Some(TIMEOUT))
                    // A forgotten LIMIT does not bring a whole table.
                    .init(vec![format!(
                        "SET SESSION sql_select_limit = {}",
                        MAX_ROWS + 1
                    )]);
                Conn::My(Box::new(mysql::Conn::new(opts).map_err(my_error)?))
            }
            Engine::Postgres => {
                let mut config = postgres::Config::new();
                config.host("127.0.0.1").port(to.port).user(&to.user);
                config.connect_timeout(TIMEOUT).application_name("clycody");
                if !to.database.is_empty() {
                    config.dbname(&to.database);
                }
                if let Some(p) = password {
                    config.password(p);
                }
                let mut client = config.connect(NoTls).map_err(|e| pg_error(&e))?;
                // `value` relies on it.
                let set = client.simple_query("SET standard_conforming_strings = on");
                set.map_err(|e| pg_error(&e))?;
                Conn::Pg(Box::new(client))
            }
            Engine::Sqlite => {
                // Never makes a file.
                let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
                let c = rusqlite::Connection::open_with_flags(&to.database, flags);
                Conn::Lite(c.map_err(lite_error)?)
            }
        };
        let engine = to.engine;
        Ok(Self { engine, conn })
    }

    /// Schemas and tables, without those of the system.
    pub fn catalog(&mut self) -> Result<Catalog, Error> {
        let sql = match self.engine {
            Engine::MySql => {
                "SELECT schema_name FROM information_schema.schemata \
                 WHERE schema_name NOT IN \
                 ('information_schema', 'mysql', 'performance_schema', 'sys') \
                 ORDER BY 1 LIMIT 100000"
            }
            Engine::Postgres => {
                "SELECT nspname FROM pg_catalog.pg_namespace \
                 WHERE nspname <> 'information_schema' AND nspname NOT LIKE 'pg\\_%' ORDER BY 1"
            }
            Engine::Sqlite => "SELECT ''",
        };
        let raw = self.conn.run(sql, usize::MAX)?;
        Ok(Catalog {
            schemas: raw.rows.iter().map(|r| text(r.first()).into()).collect(),
            tables: self.tables()?,
        })
    }

    fn tables(&mut self) -> Result<Vec<Table>, Error> {
        let sql = match self.engine {
            Engine::MySql => {
                "SELECT table_schema, table_name, table_type FROM information_schema.tables \
                 WHERE table_schema NOT IN \
                 ('information_schema', 'mysql', 'performance_schema', 'sys') \
                 ORDER BY 1, 2 LIMIT 100000"
            }
            Engine::Postgres => {
                "SELECT table_schema, table_name, table_type FROM information_schema.tables \
                 WHERE table_schema NOT IN ('information_schema', 'pg_catalog') ORDER BY 1, 2"
            }
            Engine::Sqlite => {
                "SELECT '', name, type FROM sqlite_schema \
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
                 ORDER BY 2"
            }
        };
        let raw = self.conn.run(sql, usize::MAX)?;
        let table = |r: &Vec<Cell>| Table {
            schema: text(r.first()).into(),
            name: text(r.get(1)).into(),
            view: text(r.get(2)).to_lowercase().contains("view"),
        };
        Ok(raw.rows.iter().map(table).collect())
    }

    fn full_name(&self, t: &Table) -> String {
        let own = name(self.engine, &t.name);
        match t.schema.as_str() {
            "" => own,
            schema => format!("{}.{own}", name(self.engine, schema)),
        }
    }

    /// Names of the columns of the primary key.
    fn key(&mut self, t: &Table) -> Result<Vec<String>, Error> {
        let (schema, table) = (
            value(self.engine, Some(&t.schema)),
            value(self.engine, Some(&t.name)),
        );
        let sql = match self.engine {
            Engine::Sqlite => {
                format!("SELECT name FROM pragma_table_info({table}) WHERE pk > 0 ORDER BY pk")
            }
            Engine::MySql => format!(
                "SELECT column_name FROM information_schema.key_column_usage \
                 WHERE constraint_name = 'PRIMARY' AND table_schema = {schema} \
                 AND table_name = {table} ORDER BY ordinal_position"
            ),
            Engine::Postgres => format!(
                "SELECT k.column_name FROM information_schema.table_constraints c \
                 JOIN information_schema.key_column_usage k \
                 USING (constraint_schema, constraint_name, table_schema, table_name) \
                 WHERE c.constraint_type = 'PRIMARY KEY' AND table_schema = {schema} \
                 AND table_name = {table} ORDER BY k.ordinal_position"
            ),
        };
        let raw = self.conn.run(&sql, usize::MAX)?;
        Ok(raw.rows.iter().map(|r| text(r.first()).into()).collect())
    }

    /// Up to [`PAGE`] rows of `t`, from row `from` on.
    pub fn rows(&mut self, t: &Table, from: usize) -> Result<Grid, Error> {
        let key = self.key(t)?;
        let order: Vec<String> = key.iter().map(|k| name(self.engine, k)).collect();
        let order = match order.is_empty() {
            true => String::new(),
            false => format!(" ORDER BY {}", order.join(", ")),
        };
        let table = self.full_name(t);
        let sql = format!(
            "SELECT * FROM {table}{order} LIMIT {} OFFSET {from}",
            PAGE + 1
        );
        let raw = self.conn.run(&sql, PAGE + 1)?;
        let at = |k: &String| raw.columns.iter().position(|c| c == k);
        let key: Option<Vec<usize>> = key.iter().map(at).collect();
        Ok(grid(raw, PAGE, key.unwrap_or_default()))
    }

    /// Runs what the user typed, in MySQL inside database `schema` unless
    /// that is empty.
    pub fn query(&mut self, schema: &str, sql: &str) -> Result<Outcome, Error> {
        if self.engine == Engine::MySql && !schema.is_empty() {
            self.conn
                .run(&format!("USE {}", name(self.engine, schema)), 0)?;
        }
        let raw = self.conn.run(sql, MAX_ROWS + 1)?;
        Ok(match raw.columns.is_empty() {
            true => Outcome::Changed(raw.changed),
            false => Outcome::Rows(grid(raw, MAX_ROWS, Vec::new())),
        })
    }

    /// Changes one value of the row whose primary key is `key`.
    pub fn update(
        &mut self,
        t: &Table,
        key: &[(String, String)],
        column: &str,
        new: Option<&str>,
    ) -> Result<(), Error> {
        let (table, column) = (self.full_name(t), name(self.engine, column));
        let new = value(self.engine, new);
        self.one(&format!("UPDATE {table} SET {column} = {new}"), key)
    }

    /// Deletes the row whose primary key is `key`.
    pub fn delete(&mut self, t: &Table, key: &[(String, String)]) -> Result<(), Error> {
        let table = self.full_name(t);
        self.one(&format!("DELETE FROM {table}"), key)
    }

    /// Runs `sql` for the row with `key`; if that is not exactly one row,
    /// nothing happens.
    fn one(&mut self, sql: &str, key: &[(String, String)]) -> Result<(), Error> {
        if key.is_empty() {
            return Err(Error::Other("The table has no primary key".into()));
        }
        let part = |(k, v): &(String, String)| {
            format!("{} = {}", name(self.engine, k), value(self.engine, Some(v)))
        };
        let wher: Vec<String> = key.iter().map(part).collect();
        let sql = format!("{sql} WHERE {}", wher.join(" AND "));
        self.conn.run("BEGIN", 0)?;
        let result = self.conn.run(&sql, 0).and_then(|raw| match raw.changed {
            // MySQL does not count a row that had the value already.
            0 if self.engine == Engine::MySql && sql.starts_with("UPDATE") => Ok(()),
            1 => Ok(()),
            0 => Err(Error::Other("The row is no longer there".into())),
            n => Err(Error::Other(format!("That would change {n} rows"))),
        });
        let end = if result.is_ok() { "COMMIT" } else { "ROLLBACK" };
        let ended = self.conn.run(end, 0);
        result.and(ended.map(drop))
    }
}

fn grid(raw: Raw, max: usize, key: Vec<usize>) -> Grid {
    let more = raw.rows.len() > max;
    let mut rows = raw.rows;
    rows.truncate(max);
    Grid {
        columns: raw.columns,
        rows,
        key,
        more,
    }
}
