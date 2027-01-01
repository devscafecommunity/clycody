//! The Databases tab: connections and their tables on the left, rows on the
//! right.
//!
//! The app queues [`DbRequest`]s in `db_out`. The UI loop hands them to a
//! [`Pool`], which has a thread for each connection, and the answers come
//! back through [`App::db_event`]. A password goes from its prompt to that
//! thread and is kept nowhere else.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::{fs, thread};

use clycody_core::DocId;
use clycody_db::{Catalog, Cell, Db, Error, Grid, Outcome, PAGE, Table, Target};
use clycody_layout::{Key, PaneId, Rect, TabContent};
use clycody_syntax::Lang;
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::input::KeyInput;
use crate::list::{self, ListPos};
use crate::prompt::{LineInput, Purpose};

/// Widest column of the grid.
const MAX_COLUMN: usize = 32;
/// Narrower tabs show the list or the rows, not both.
const SIDE_BY_SIDE: u16 = 70;

/// A password. It is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// Primary key of a row: columns and values.
pub type RowKey = Vec<(String, String)>;

/// What to do on a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Connect and list the tables.
    Connect(Option<Secret>),
    /// Read rows of a table from this one on.
    Rows(Table, usize),
    /// Read the list of tables again.
    Tables,
    /// Run what was typed inside this schema; empty for none.
    Query(String, String),
    /// Change a value.
    Update(Table, RowKey, String, Option<String>),
    /// Delete a row.
    Delete(Table, RowKey),
    /// Disconnect.
    Close,
}

/// Work for the UI loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbRequest {
    /// Which database.
    pub target: Target,
    /// What to do.
    pub job: Job,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Connected, or the tables changed.
    Tables(Result<Catalog, Error>),
    /// Rows of a table.
    Rows(Table, usize, Result<Grid, Error>),
    /// A query ran.
    Query(Result<Outcome, Error>),
    /// A row was changed or deleted, or not.
    Changed(Result<(), Error>),
}

/// An answer and where it is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbEvent {
    /// Which database.
    pub target: Target,
    /// The answer.
    pub answer: Answer,
}

/// Threads with open connections.
#[derive(Debug, Default)]
pub struct Pool(HashMap<Target, crossbeam_channel::Sender<Job>>);

impl Pool {
    /// Hands over `req`; `emit` gets the answers.
    pub fn send(&mut self, req: DbRequest, emit: impl Fn(DbEvent) + Send + 'static) {
        let DbRequest { target, job } = req;
        if matches!(job, Job::Close) {
            self.0.remove(&target);
            return;
        }
        if matches!(job, Job::Connect(_)) {
            let (jobs, queue) = crossbeam_channel::unbounded();
            self.0.insert(target.clone(), jobs);
            let at = target.clone();
            let _ = thread::Builder::new()
                .name("clycody-db".into())
                .spawn(move || serve(&at, &queue, &emit));
        }
        if let Some(jobs) = self.0.get(&target) {
            let _ = jobs.send(job);
        }
    }
}

fn serve(target: &Target, queue: &crossbeam_channel::Receiver<Job>, emit: &dyn Fn(DbEvent)) {
    let mut db: Option<Db> = None;
    for job in queue {
        let say = |answer| {
            emit(DbEvent {
                target: target.clone(),
                answer,
            });
        };
        if let Job::Connect(password) = &job {
            let password = password.as_ref().map(|p| p.0.as_str());
            match Db::connect(target, password) {
                Ok(new) => db = Some(new),
                Err(e) => return say(Answer::Tables(Err(e))),
            }
        }
        let Some(db) = db.as_mut() else {
            return;
        };
        match job {
            Job::Connect(_) | Job::Tables => say(Answer::Tables(db.catalog())),
            Job::Rows(t, from) => {
                let rows = db.rows(&t, from);
                say(Answer::Rows(t, from, rows));
            }
            Job::Query(schema, sql) => {
                let result = db.query(&schema, &sql);
                let only_read = matches!(result, Ok(Outcome::Rows(_)));
                say(Answer::Query(result));
                if !only_read {
                    // Perhaps a table was made or dropped.
                    say(Answer::Tables(db.catalog()));
                }
            }
            Job::Update(t, key, column, new) => {
                say(Answer::Changed(db.update(
                    &t,
                    &key,
                    &column,
                    new.as_deref(),
                )));
            }
            Job::Delete(t, key) => say(Answer::Changed(db.delete(&t, &key))),
            Job::Close => return,
        }
    }
}

/// How a connection is doing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Link {
    /// Not connected.
    #[default]
    Off,
    /// Connecting.
    Connecting,
    /// Connected.
    Up(Catalog),
    /// Why it did not connect.
    Failed(String),
}

/// A saved database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Where it is.
    pub target: Target,
    /// How it is doing.
    pub link: Link,
    /// Schema the last query ran in.
    using: String,
}

/// A row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A database, by index.
    Database(usize),
    /// A schema, by both indexes.
    Schema(usize, usize),
    /// A table, by both indexes.
    Table(usize, usize),
}

/// What the rows are of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A table, from this row on.
    Table(Table, usize),
    /// A query.
    Query(String),
}

/// Rows on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    /// Database.
    pub target: Target,
    /// What they are of.
    pub source: Source,
    /// The rows; `None` while they are read.
    pub grid: Option<Result<Grid, String>>,
    /// Width of each column.
    pub widths: Vec<u16>,
    /// Selected row and scroll position.
    pub pos: ListPos,
    /// Selected column.
    pub column: usize,
    /// First column on screen.
    pub left: usize,
}

impl Sheet {
    fn new(target: Target, source: Source) -> Self {
        Self {
            target,
            source,
            grid: None,
            widths: Vec::new(),
            pos: ListPos::default(),
            column: 0,
            left: 0,
        }
    }

    /// The rows, if they are there.
    pub fn rows(&self) -> Option<&Grid> {
        self.grid.as_ref()?.as_ref().ok()
    }

    fn fill(&mut self, grid: Result<Grid, String>) {
        if let Ok(g) = &grid {
            let width = |c: usize| {
                let cells = g.rows.iter().filter_map(|r| r.get(c));
                let widest = cells.map(|v| one_line(v).width()).max().unwrap_or(0);
                widest.max(g.columns[c].width()).clamp(1, MAX_COLUMN) as u16
            };
            self.widths = (0..g.columns.len()).map(width).collect();
            self.column = self.column.min(g.columns.len().saturating_sub(1));
            let row = self.pos.selected;
            self.pos.select(row, 1, g.rows.len(), |_| false);
        }
        self.grid = Some(grid);
    }

    /// Primary key of row `row`.
    fn key(&self, row: usize) -> Option<RowKey> {
        let g = self.rows()?;
        let cells = g.rows.get(row)?;
        let part = |&c: &usize| match &cells[c] {
            Cell::Text(v) => Some((g.columns[c].clone(), v.clone())),
            _ => None,
        };
        let key: RowKey = g.key.iter().map(part).collect::<Option<_>>()?;
        (!key.is_empty()).then_some(key)
    }
}

/// Name of a schema, or of the connection without one.
fn place(target: &Target, schema: &str) -> String {
    match schema {
        "" => target.name(),
        schema => schema.into(),
    }
}

/// A value on one line.
pub fn one_line(cell: &Cell) -> String {
    match cell {
        Cell::Null => "NULL".into(),
        Cell::Binary(what) => what.clone(),
        Cell::Text(t) => {
            let short: String = t.chars().take(MAX_COLUMN * 2).collect();
            short.replace(['\n', '\r', '\t'], "↵")
        }
    }
}

/// A button at the top of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbButton {
    /// Type a query.
    Query,
    /// Add a database.
    Add,
}

/// Buttons and their labels, left to right.
pub const BUTTONS: [(DbButton, &str); 2] = [
    (DbButton::Query, " Query "),
    (DbButton::Add, " Add database "),
];

/// Part of the tab with the keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Area {
    /// Databases and tables.
    #[default]
    List,
    /// Rows.
    Rows,
    /// The SQL editor.
    Sql,
}

/// State of the tab.
#[derive(Debug, Default)]
pub struct DbState {
    /// File with the saved databases.
    pub file: Option<PathBuf>,
    /// Databases.
    pub all: Vec<Connection>,
    /// Rows of the list.
    pub rows: Vec<Row>,
    /// Selected row and scroll position of the list.
    pub pos: ListPos,
    /// Rows of a table or query.
    pub sheet: Option<Sheet>,
    /// Where the keyboard is.
    pub area: Area,
    /// Text of the SQL editor, once it was opened.
    sql: Option<DocId>,
    /// The SQL editor is on screen.
    sql_open: bool,
    loaded: bool,
}

/// Areas of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbLayout {
    /// Title and buttons.
    pub top: Rect,
    /// Databases and tables.
    pub list: Rect,
    /// Line between both.
    pub line: Rect,
    /// What the rows are of.
    pub title: Rect,
    /// Column names.
    pub head: Rect,
    /// Rows.
    pub body: Rect,
    /// Heading of the SQL editor.
    pub sql_head: Rect,
    /// The SQL editor.
    pub sql: Rect,
    /// Keys.
    pub hint: Rect,
}

impl DbState {
    /// The document of the SQL editor, while that is on screen.
    pub(crate) fn sql_doc(&self) -> Option<DocId> {
        self.sql.filter(|_| self.sql_open)
    }

    /// Names to suggest in the SQL editor, with their LSP kinds: tables of
    /// the connection, columns of the table on screen.
    pub(crate) fn names(&self) -> Vec<(String, u8)> {
        const TABLE: u8 = 22;
        const COLUMN: u8 = 5;
        let mut out = Vec::new();
        if let Some(Link::Up(all)) = self.current().map(|c| &c.link) {
            out.extend(all.tables.iter().map(|t| (t.name.clone(), TABLE)));
        }
        if let Some(g) = self.sheet.as_ref().and_then(Sheet::rows) {
            out.extend(g.columns.iter().map(|c| (c.clone(), COLUMN)));
        }
        out
    }

    /// Where SQL runs: the name of the schema or connection.
    pub fn sql_place(&self) -> Option<String> {
        let c = self.current()?;
        Some(place(&c.target, &self.schema()))
    }

    /// Divides a tab's body.
    pub fn layout(&self, body: Rect) -> DbLayout {
        let l = list::layout(body);
        let none = Rect::new(l.list.x, l.list.y, 0, 0);
        let (list, line, right) = match (body.w >= SIDE_BY_SIDE, self.area != Area::List) {
            (true, _) => {
                let (list, right) = l.list.take_left((l.list.w / 4).clamp(24, 40));
                let (line, right) = right.take_left(1);
                (list, line, right)
            }
            (false, true) => (none, none, l.list),
            (false, false) => (l.list, none, none),
        };
        let sql = if self.sql_open {
            right.h.div_ceil(2)
        } else {
            0
        };
        let (right, sql) = right.take_bottom(sql);
        let (sql_head, sql) = sql.take_top(sql.h.min(1));
        let (title, rest) = right.take_top(right.h.min(1));
        let (head, body) = rest.take_top(rest.h.min(1));
        DbLayout {
            top: l.top,
            list,
            line,
            title,
            head,
            body,
            sql_head,
            sql,
            hint: l.hint,
        }
    }

    /// What stays the same about a row when the list changes.
    fn key(&self, row: Row) -> Option<(Target, String, String)> {
        let (Row::Database(i) | Row::Schema(i, _) | Row::Table(i, _)) = row;
        let c = self.all.get(i)?;
        let (schema, table) = match (row, &c.link) {
            (Row::Schema(_, s), Link::Up(all)) => (all.schemas.get(s)?.clone(), String::new()),
            (Row::Table(_, t), Link::Up(all)) => {
                let t = all.tables.get(t)?;
                (t.schema.clone(), t.name.clone())
            }
            _ => Default::default(),
        };
        Some((c.target.clone(), schema, table))
    }

    /// Applies `change` and lists everything again, with the same row
    /// selected.
    fn update(&mut self, change: impl FnOnce(&mut Self)) {
        let row = self.rows.get(self.pos.selected);
        let keep = row.and_then(|r| self.key(*r));
        change(self);
        self.refresh_rows();
        let is_it = |r: &Row| keep.is_some() && self.key(*r) == keep;
        if let Some(row) = self.rows.iter().position(is_it) {
            self.select(row, 1);
        }
    }

    fn refresh_rows(&mut self) {
        self.rows.clear();
        for (i, c) in self.all.iter().enumerate() {
            self.rows.push(Row::Database(i));
            let Link::Up(all) = &c.link else {
                continue;
            };
            for (s, schema) in all.schemas.iter().enumerate() {
                if !schema.is_empty() {
                    self.rows.push(Row::Schema(i, s));
                }
                let tables = all.tables.iter().enumerate();
                let inside = tables.filter(|(_, t)| t.schema == *schema);
                self.rows.extend(inside.map(|(t, _)| Row::Table(i, t)));
            }
        }
        self.select(self.pos.selected, 1);
    }

    fn select(&mut self, row: usize, by: isize) {
        self.pos.select(row, by, self.rows.len(), |_| false);
    }

    /// Schema of the selected row; on a connection, the one used last.
    fn schema(&self) -> String {
        let row = self.rows.get(self.pos.selected).copied();
        let schema = row.and_then(|r| self.key(r)).map(|k| k.1);
        let last = || self.current().map(|c| c.using.clone());
        let schema = schema.filter(|s| !s.is_empty()).or_else(last);
        schema.unwrap_or_default()
    }

    /// The database of the selected row.
    fn current(&self) -> Option<&Connection> {
        let (Row::Database(i) | Row::Schema(i, _) | Row::Table(i, _)) =
            *self.rows.get(self.pos.selected)?;
        self.all.get(i)
    }

    fn connection(&mut self, target: &Target) -> Option<&mut Connection> {
        self.all.iter_mut().find(|c| c.target == *target)
    }
}

impl App {
    /// Sets the file with the saved databases.
    pub fn set_databases_file(&mut self, file: Option<PathBuf>) {
        self.db.file = file;
    }

    /// Opens the Databases tab, or goes back to the document from it.
    pub(crate) fn toggle_databases(&mut self) {
        if self.tab_has_keys(TabContent::Databases) {
            return self.leave_tool();
        }
        if !std::mem::replace(&mut self.db.loaded, true) {
            let text = self
                .db
                .file
                .as_ref()
                .and_then(|f| fs::read_to_string(f).ok());
            for line in text.unwrap_or_default().lines() {
                if let Ok((target, _)) = Target::parse(line, &self.root) {
                    let link = Link::Off;
                    self.db.all.push(Connection {
                        target,
                        link,
                        using: String::new(),
                    });
                }
            }
            self.db.refresh_rows();
        }
        self.show_tab(TabContent::Databases);
        self.db.pos.reveal();
        self.db_read_lists();
    }

    /// Reads the tables of every connection again: migrations and other
    /// programs change them too.
    fn db_read_lists(&mut self) {
        let up = self.db.all.iter().filter(|c| matches!(c.link, Link::Up(_)));
        let all: Vec<Target> = up.map(|c| c.target.clone()).collect();
        for target in all {
            self.db_send(&target, Job::Tables);
        }
    }

    fn save_databases(&mut self) {
        self.db.refresh_rows();
        let Some(file) = &self.db.file else {
            return;
        };
        let all = self.db.all.iter().map(|c| format!("{}\n", c.target));
        let text: String = all.collect();
        let dir = file.parent().map_or(Ok(()), fs::create_dir_all);
        if let Err(e) = dir.and_then(|()| fs::write(file, text)) {
            self.warn(format!("The databases were not saved: {e}"));
        }
    }

    fn db_send(&mut self, target: &Target, job: Job) {
        self.db_out.push(DbRequest {
            target: target.clone(),
            job,
        });
    }

    /// Connects to `target`.
    fn db_connect(&mut self, target: &Target, password: Option<String>) {
        if let Some(c) = self.db.connection(target) {
            c.link = Link::Connecting;
        }
        self.db.refresh_rows();
        self.db_send(target, Job::Connect(password.map(Secret)));
    }

    fn db_disconnect(&mut self, target: &Target) {
        if let Some(c) = self.db.connection(target) {
            c.link = Link::Off;
        }
        if self.db.sheet.as_ref().is_some_and(|s| s.target == *target) {
            self.db.sheet = None;
            self.db.area = Area::List;
        }
        self.db_send(target, Job::Close);
        self.db.refresh_rows();
    }

    /// Applies an answer.
    pub fn db_event(&mut self, ev: DbEvent) {
        let DbEvent { target, answer } = ev;
        let of_sheet = self.db.sheet.as_ref().is_some_and(|s| s.target == target);
        match answer {
            Answer::Tables(result) => self.db_tables(&target, result),
            Answer::Rows(table, from, result) => {
                let source = Source::Table(table, from);
                if let Some(s) = self
                    .db
                    .sheet
                    .as_mut()
                    .filter(|s| of_sheet && s.source == source)
                {
                    s.fill(result.map_err(|e| e.to_string()));
                }
            }
            Answer::Query(result) => {
                let sheet = self.db.sheet.as_mut();
                let query = |s: &&mut Sheet| of_sheet && matches!(s.source, Source::Query(_));
                let Some(s) = sheet.filter(query) else {
                    return;
                };
                match result {
                    Ok(Outcome::Rows(grid)) => s.fill(Ok(grid)),
                    Ok(Outcome::Changed(n)) => {
                        s.fill(Ok(Grid::default()));
                        self.info(format!("Done: {n} rows changed"));
                    }
                    Err(e) => s.fill(Err(e.to_string())),
                }
            }
            Answer::Changed(result) => {
                match result {
                    Ok(()) => self.info("Saved in the database"),
                    Err(e) => self.warn(format!("Not changed: {e}")),
                }
                if of_sheet {
                    self.db_reload();
                }
            }
        }
    }

    fn db_tables(&mut self, target: &Target, result: Result<Catalog, Error>) {
        // Disconnected, or removed, meanwhile.
        if self
            .db
            .connection(target)
            .is_none_or(|c| c.link == Link::Off)
        {
            return;
        }
        let wrong = match &result {
            Err(Error::Password(why)) => Some(why.clone()),
            _ => None,
        };
        let link = match result {
            Ok(all) => Link::Up(all),
            Err(e) => Link::Failed(e.to_string()),
        };
        self.db.update(|d| {
            if let Some(c) = d.connection(target) {
                c.link = link;
            }
        });
        if let Some(why) = wrong {
            if self.tab_has_keys(TabContent::Databases) && self.prompt.is_none() {
                self.ask_password(target.clone(), &why);
            }
        }
    }

    /// Reads the lists and the open table again. A query is not run twice.
    pub(crate) fn db_reload_all(&mut self) {
        self.db_read_lists();
        let sheet = self.db.sheet.as_ref();
        if sheet.is_some_and(|s| matches!(s.source, Source::Table(..))) {
            self.db_reload();
        }
    }

    /// Reads the rows on screen again.
    fn db_reload(&mut self) {
        let Some(s) = &self.db.sheet else {
            return;
        };
        let job = match &s.source {
            Source::Table(t, from) => Job::Rows(t.clone(), *from),
            // Running it twice might not be harmless.
            Source::Query(_) => return self.info("Q runs the query again"),
        };
        let target = s.target.clone();
        self.db_send(&target, job);
    }

    fn open_table(&mut self, target: Target, table: Table) {
        self.db_send(&target, Job::Rows(table.clone(), 0));
        self.db.sheet = Some(Sheet::new(target, Source::Table(table, 0)));
        self.db.area = Area::Rows;
    }

    /// Goes `by` pages on in the table.
    fn db_page(&mut self, by: isize) {
        let Some(s) = self.db.sheet.as_mut() else {
            return;
        };
        let more = s.rows().is_some_and(|g| g.more);
        let Source::Table(table, from) = &mut s.source else {
            return;
        };
        if (by > 0 && !more) || (by < 0 && *from == 0) {
            return;
        }
        *from = from.saturating_add_signed(by * PAGE as isize);
        let job = Job::Rows(table.clone(), *from);
        s.grid = None;
        // Going back continues from the bottom.
        let row = if by < 0 { PAGE - 1 } else { 0 };
        s.pos.select(row, 1, PAGE, |_| false);
        let target = s.target.clone();
        self.db_send(&target, job);
    }

    // ----- questions ------------------------------------------------------

    fn ask_database(&mut self) {
        self.open_prompt(
            Purpose::AddDatabase,
            " Add a database ".into(),
            Some(LineInput::default()),
            "mysql://root@127.0.0.1:3306/shop · postgres://… · data.sqlite",
        );
    }

    fn ask_password(&mut self, target: Target, note: &str) {
        let title = format!(" Password of {} ", target.user);
        self.open_prompt(
            Purpose::DbPassword(target),
            title,
            Some(LineInput::default()),
            note,
        );
    }

    /// Opens the SQL editor, or goes to it. Its text stays until clycody
    /// closes.
    fn show_sql(&mut self) {
        let Some(c) = self.db.current() else {
            return self.ask_database();
        };
        if !matches!(c.link, Link::Up(_)) {
            return self.info("Enter connects to it first");
        }
        if self.db.sql.is_none() {
            self.db.sql = Some(self.new_text(Lang::Sql));
        }
        self.db.sql_open = true;
        self.db.area = Area::Sql;
    }

    fn hide_sql(&mut self) {
        self.db.sql_open = false;
        self.leave_sql();
        self.completion = None;
    }

    /// Takes the keyboard from the SQL editor.
    fn leave_sql(&mut self) {
        if self.db.area == Area::Sql {
            self.db.area = match self.db.sheet {
                Some(_) => Area::Rows,
                None => Area::List,
            };
        }
    }

    /// Runs the selected SQL, or the statement at the cursor.
    pub(crate) fn db_run(&mut self) {
        let tab = self
            .ws
            .active_tab()
            .filter(|t| t.content == TabContent::Databases);
        let sql = tab.map(|t| t.id).zip(self.db.sql_doc());
        let Some((tab, doc)) = sql else {
            return self.info("Open a query in the Databases tab first");
        };
        let Some(c) = self.db.current() else {
            return self.info("Select a database in the list");
        };
        if !matches!(c.link, Link::Up(_)) {
            return self.info("That database is not connected");
        }
        let (target, schema) = (c.target.clone(), self.db.schema());
        let (text, sel) = (
            self.docs[&doc].text(),
            self.views.get(&tab).map(|v| v.sel).unwrap_or_default(),
        );
        let part = match sel.is_empty() {
            true => clycody_db::statement_at(&text, sel.head),
            false => sel.range().start..sel.range().end,
        };
        let sql: String = text.chars().skip(part.start).take(part.len()).collect();
        self.completion = None;
        if let Err(e) = self.db_query(&target, &schema, &sql, false) {
            self.info(e);
        }
    }

    /// A press at this place, if it is in the SQL editor: takes the keyboard
    /// there. Returns whether it was.
    pub(crate) fn press_sql(&mut self, pane: PaneId, col: u16, row: u16) -> bool {
        let here = self.content_in(pane) == Some(TabContent::Databases);
        let hit = here && self.db.layout(self.body_of(pane)).sql.contains(col, row);
        if hit {
            self.db.area = Area::Sql;
        }
        hit
    }

    /// Where the text of the tab in `pane` is edited.
    pub(crate) fn text_rect(&self, pane: PaneId) -> Rect {
        let body = self.body_of(pane);
        match self.content_in(pane) {
            Some(TabContent::Databases) => self.db.layout(body).sql,
            _ => body,
        }
    }

    /// Adds the database typed and connects to it.
    pub(crate) fn add_database(&mut self, text: &str) -> Result<(), String> {
        let (target, password) = Target::parse(text, &self.root)?;
        if self.db.connection(&target).is_none() {
            let link = Link::Off;
            self.db.all.push(Connection {
                target: target.clone(),
                link,
                using: String::new(),
            });
            self.save_databases();
        }
        let all = &self.db.all;
        let is_it = |r: &Row| matches!(r, Row::Database(i) if all[*i].target == target);
        if let Some(row) = self.db.rows.iter().position(is_it) {
            self.db.select(row, 1);
        }
        self.db_connect(&target, password);
        Ok(())
    }

    /// The password typed for `target`.
    pub(crate) fn db_password(&mut self, target: &Target, text: &str) -> Result<(), String> {
        self.db_connect(target, Some(text.into()));
        Ok(())
    }

    /// Runs the query typed; asks first if it may do harm.
    pub(crate) fn db_query(
        &mut self,
        target: &Target,
        schema: &str,
        sql: &str,
        sure: bool,
    ) -> Result<(), String> {
        let sql = sql.trim();
        if sql.is_empty() {
            return Err("There is no SQL here to run".into());
        }
        if let Some(why) = clycody_db::dangerous(sql).filter(|_| !sure) {
            self.open_prompt(
                Purpose::DbQuery(target.clone(), schema.into(), sql.into()),
                format!(" {why} Run it on {}? ", place(target, schema)),
                None,
                "Enter: yes · Esc: no",
            );
            return Ok(());
        }
        let sql = sql.to_string();
        if let Some(c) = self.db.connection(target) {
            c.using = schema.into();
        }
        self.db_send(target, Job::Query(schema.into(), sql.clone()));
        // The keyboard stays in the editor, to go on writing.
        self.db.sheet = Some(Sheet::new(target.clone(), Source::Query(sql)));
        Ok(())
    }

    /// The selected row: its table and key; says why if it cannot change.
    fn db_row(&mut self) -> Option<(Table, RowKey)> {
        let s = self.db.sheet.as_ref()?;
        s.rows()?.rows.get(s.pos.selected)?;
        let Source::Table(t, _) = &s.source else {
            self.info("Open the table to change its rows");
            return None;
        };
        let (t, key) = (t.clone(), s.key(s.pos.selected));
        if key.is_none() {
            self.info("Without a primary key, rows are changed with a query (Q)");
        }
        Some((t, key?))
    }

    fn ask_cell(&mut self) {
        let Some((table, key)) = self.db_row() else {
            return;
        };
        let Some(s) = &self.db.sheet else { return };
        let Some(g) = s.rows() else { return };
        let (target, column) = (s.target.clone(), g.columns[s.column].clone());
        let text = match &g.rows[s.pos.selected][s.column] {
            Cell::Null => String::new(),
            Cell::Text(t) if !t.contains(['\n', '\r', '\t']) => t.clone(),
            _ => return self.info("This value is changed with a query (Q)"),
        };
        let title = format!(" {}.{column} ", table.name);
        self.open_prompt(
            Purpose::DbCell(target, Box::new((table, key, column))),
            title,
            Some(LineInput::new(text.clone(), text.len())),
            "Enter: save in the database · Esc: cancel",
        );
    }

    /// The value typed for a cell.
    pub(crate) fn db_set(
        &mut self,
        target: &Target,
        (table, key, column): &(Table, RowKey, String),
        new: Option<&str>,
    ) -> Result<(), String> {
        let new = new.map(str::to_string);
        let job = Job::Update(table.clone(), key.clone(), column.clone(), new);
        self.db_send(target, job);
        Ok(())
    }

    fn db_null(&mut self) {
        let Some((table, key)) = self.db_row() else {
            return;
        };
        let Some(s) = &self.db.sheet else { return };
        let Some(g) = s.rows() else { return };
        let (target, column) = (s.target.clone(), g.columns[s.column].clone());
        let title = format!(" Set {}.{column} to NULL? ", table.name);
        let what = Box::new((table, key, column));
        self.open_prompt(
            Purpose::DbNull(target, what),
            title,
            None,
            "Enter: yes · Esc: no",
        );
    }

    fn ask_delete_row(&mut self) {
        let Some((table, key)) = self.db_row() else {
            return;
        };
        let Some(s) = &self.db.sheet else { return };
        let target = s.target.clone();
        let which: Vec<String> = key.iter().map(|(k, v)| format!("{k} = {v}")).collect();
        let title = format!(" Delete {} where {}? ", table.name, which.join(", "));
        let what = Box::new((table, key));
        self.open_prompt(
            Purpose::DbDelete(target, what),
            title,
            None,
            "Enter: yes · Esc: no",
        );
    }

    /// Deletes the row that was asked about.
    pub(crate) fn db_delete(
        &mut self,
        target: &Target,
        (table, key): &(Table, RowKey),
    ) -> Result<(), String> {
        self.db_send(target, Job::Delete(table.clone(), key.clone()));
        Ok(())
    }

    // ----- input ----------------------------------------------------------

    fn db_enter(&mut self) {
        let d = &self.db;
        let Some(row) = d.rows.get(d.pos.selected).copied() else {
            return self.ask_database();
        };
        let (Row::Database(i) | Row::Schema(i, _) | Row::Table(i, _)) = row;
        let c = d.all[i].clone();
        match (row, c.link) {
            (Row::Table(_, t), Link::Up(all)) => self.open_table(c.target, all.tables[t].clone()),
            (Row::Schema(..), _) => self.show_sql(),
            (_, Link::Up(_) | Link::Connecting) => self.db_disconnect(&c.target),
            _ => self.db_connect(&c.target, None),
        }
    }

    fn db_forget(&mut self) {
        let d = &self.db;
        let Some(Row::Database(i)) = d.rows.get(d.pos.selected).copied() else {
            return self.info("Select a database: X removes it from this list");
        };
        let target = d.all[i].target.clone();
        self.db_disconnect(&target);
        self.db.all.remove(i);
        self.save_databases();
    }

    /// A key in the tab that no shortcut took.
    pub(crate) fn db_key(&mut self, key: KeyInput) {
        let key = key.chord.key;
        if self.db.area == Area::Sql {
            // Every other key is for its text.
            return match self.completion.take() {
                Some(_) => {}
                None => self.leave_sql(),
            };
        }
        match key {
            Key::Char('q') => return self.show_sql(),
            Key::Char('a') => return self.ask_database(),
            Key::Tab if self.db.sheet.is_some() => {
                self.db.area = match self.db.area {
                    Area::List => Area::Rows,
                    _ => Area::List,
                };
                return;
            }
            _ => {}
        }
        if self.db.area == Area::Rows {
            return self.db_rows_key(key);
        }
        let d = &mut self.db;
        match key {
            Key::Up => d.select(d.pos.selected.saturating_sub(1), -1),
            Key::Down => d.select(d.pos.selected + 1, 1),
            Key::Home => d.select(0, 1),
            Key::End => d.select(usize::MAX, -1),
            Key::PageUp => d.select(d.pos.selected.saturating_sub(10), -1),
            Key::PageDown => d.select(d.pos.selected + 10, 1),
            Key::Right if d.sheet.is_some() => d.area = Area::Rows,
            Key::Enter => self.db_enter(),
            Key::Char('r') => self.db_read_lists(),
            Key::Delete | Key::Char('x') => self.db_forget(),
            Key::Esc if d.sql_open => self.hide_sql(),
            Key::Esc => self.leave_tool(),
            _ => {}
        }
    }

    fn db_rows_key(&mut self, key: Key) {
        let Some(s) = self.db.sheet.as_mut() else {
            self.db.area = Area::List;
            return;
        };
        let (rows, columns) = s.rows().map_or((0, 0), |g| (g.rows.len(), g.columns.len()));
        let (row, last) = (s.pos.selected, rows.saturating_sub(1));
        let mut go = |to: usize| s.pos.select(to, 1, rows, |_| false);
        match key {
            Key::Up | Key::PageUp if row == 0 => self.db_page(-1),
            Key::Down | Key::PageDown if row == last => self.db_page(1),
            Key::Up => go(row - 1),
            Key::Down => go(row + 1),
            Key::PageUp => go(row.saturating_sub(20)),
            Key::PageDown => go(row + 20),
            Key::Home => go(0),
            Key::End => go(last),
            Key::Left if s.column == 0 => self.db.area = Area::List,
            Key::Left => s.column -= 1,
            Key::Right => s.column = (s.column + 1).min(columns.saturating_sub(1)),
            Key::Enter => self.ask_cell(),
            Key::Char('n') => self.db_null(),
            Key::Char('r') => self.db_reload(),
            Key::Delete | Key::Char('x') => self.ask_delete_row(),
            Key::Esc => self.db.area = Area::List,
            _ => {}
        }
    }

    /// A left click in the tab in `pane`.
    pub(crate) fn db_click(&mut self, pane: PaneId, col: u16, row: u16) {
        let l = self.db.layout(self.body_of(pane));
        let mut buttons = list::buttons(l.top, &BUTTONS).into_iter();
        match buttons.find(|b| b.1.contains(col, row)).map(|b| b.0) {
            Some(DbButton::Query) if self.db.area == Area::Sql => return self.hide_sql(),
            Some(DbButton::Query) => return self.show_sql(),
            Some(DbButton::Add) => return self.ask_database(),
            None => {}
        }
        let clicks = self.click_count(col, row);
        if l.list.contains(col, row) {
            self.db.area = Area::List;
            let i = self.db.pos.scroll + (row - l.list.y) as usize;
            if i >= self.db.rows.len() {
                return;
            }
            self.db.select(i, 1);
            if clicks == 2 {
                self.db_enter();
            }
            return;
        }
        let Some(s) = self.db.sheet.as_mut().filter(|_| l.body.contains(col, row)) else {
            return;
        };
        self.db.area = Area::Rows;
        let (i, rows) = (
            s.pos.scroll + (row - l.body.y) as usize,
            s.rows().map_or(0, |g| g.rows.len()),
        );
        if i >= rows {
            return;
        }
        s.pos.select(i, 1, rows, |_| false);
        let hit = s
            .columns_in(l.body)
            .find(|(_, x, w)| (*x..x + w + 1).contains(&col));
        if let Some((c, ..)) = hit {
            s.column = c;
            if clicks == 2 {
                self.ask_cell();
            }
        }
    }

    /// The wheel over the tab in `pane`.
    pub(crate) fn db_wheel(&mut self, pane: PaneId, col: u16, row: u16, n: isize) {
        let l = self.db.layout(self.body_of(pane));
        let tab = self
            .ws
            .pane(pane)
            .and_then(|p| p.active_tab())
            .map(|t| t.id);
        if let Some((tab, doc)) = tab.zip(self.db.sql_doc()) {
            if l.sql.contains(col, row) {
                return self.scroll_view(tab, doc, n);
            }
        }
        match &mut self.db.sheet {
            Some(s) if l.body.contains(col, row) => s.pos.wheel(n),
            _ => self.db.pos.wheel(n),
        }
    }

    /// Clamps the scroll positions.
    pub(crate) fn prepare_databases(&mut self) {
        let Some(pane) = self.pane_showing(TabContent::Databases) else {
            return;
        };
        let l = self.db.layout(self.body_of(pane));
        let d = &mut self.db;
        d.pos.place(d.rows.len(), l.list.h as usize);
        if let Some(s) = &mut d.sheet {
            let rows = s.rows().map_or(0, |g| g.rows.len());
            s.pos.place(rows, l.body.h as usize);
            s.left = s.left.min(s.column);
            // As far right as needed to see all of the selected column.
            while s.left < s.column {
                let shown = s.columns_in(l.body).find(|c| c.0 == s.column);
                if shown.is_some_and(|(_, x, w)| x + w <= l.body.right()) {
                    break;
                }
                s.left += 1;
            }
        }
    }
}

impl Sheet {
    /// Columns that start in `area`: index, place and width.
    pub fn columns_in(&self, area: Rect) -> impl Iterator<Item = (usize, u16, u16)> + '_ {
        let mut x = area.x + 1;
        let all = self.widths.iter().enumerate().skip(self.left);
        all.map_while(move |(i, w)| {
            let at = x;
            x = x.saturating_add(w + 2);
            (at < area.right()).then_some((i, at, *w))
        })
    }
}
