//! Pieces of SQL.

use std::ops::Range;

use crate::Engine;

/// Quotes a name.
pub(crate) fn name(engine: Engine, name: &str) -> String {
    let q = if engine == Engine::MySql { '`' } else { '"' };
    format!("{q}{}{q}", name.replace(q, &format!("{q}{q}")))
}

/// Quotes a value. The database turns it into the type of its column.
pub(crate) fn value(engine: Engine, value: Option<&str>) -> String {
    match (engine, value) {
        (_, None) => "NULL".into(),
        (_, Some("")) => "''".into(),
        // What a backslash means in quotes depends on the server's settings.
        (Engine::MySql, Some(v)) => {
            let hex: String = v.bytes().map(|b| format!("{b:02x}")).collect();
            format!("CONVERT(0x{hex} USING utf8mb4)")
        }
        (_, Some(v)) => format!("'{}'", v.replace('\'', "''")),
    }
}

/// The statement at char `at` of `sql`, without its `;`. Between two, the
/// one before.
pub fn statement_at(sql: &str, at: usize) -> Range<usize> {
    let chars: Vec<char> = sql.chars().collect();
    let mut all: Vec<Range<usize>> = Vec::new();
    let (mut i, mut start) = (0, 0);
    while i < chars.len() {
        if let Some(end) = quote(&chars[i..]) {
            i = skip(&chars, i, end);
            continue;
        }
        if chars[i] == ';' {
            all.push(start..i);
            start = i + 1;
        }
        i += 1;
    }
    all.push(start..chars.len());
    let blank = |r: &Range<usize>| words(&chars[r.clone()].iter().collect::<String>()).is_empty();
    all.retain(|r| !blank(r));
    let trim = |mut r: Range<usize>| {
        while r.start < r.end && chars[r.start].is_whitespace() {
            r.start += 1;
        }
        while r.start < r.end && chars[r.end - 1].is_whitespace() {
            r.end -= 1;
        }
        r
    };
    let mut all: Vec<Range<usize>> = all.into_iter().map(trim).collect();
    let before = all.iter().rposition(|r| r.start <= at);
    match all.is_empty() {
        true => 0..0,
        false => all.swap_remove(before.unwrap_or(0)),
    }
}

/// What ends the quote or comment that `text` starts with, if it does.
fn quote(text: &[char]) -> Option<&'static [char]> {
    Some(match text {
        ['-', '-', ..] | ['#', ..] => &['\n'],
        ['/', '*', ..] => &['*', '/'],
        ['$', '$', ..] => &['$', '$'],
        ['\'', ..] => &['\''],
        ['"', ..] => &['"'],
        ['`', ..] => &['`'],
        _ => return None,
    })
}

/// Index after the quote that starts at `i` and ends with `end`.
fn skip(chars: &[char], i: usize, end: &[char]) -> usize {
    let mut i = i + end.len();
    while i < chars.len() && !chars[i..].starts_with(end) {
        i += 1;
    }
    (i + end.len()).min(chars.len())
}

/// Words of `sql` in upper case, without comments and quoted text.
fn words(sql: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = quote(&chars[i..]) {
            i = skip(&chars, i, end);
            out.push(String::new());
            continue;
        }
        let c = chars[i];
        match c {
            ';' => out.extend([";".into(), String::new()]),
            c if c.is_alphanumeric() || c == '_' => {
                if let Some(last) = out.last_mut() {
                    last.extend(c.to_uppercase());
                }
            }
            _ => out.push(String::new()),
        }
        i += 1;
    }
    out.retain(|w| !w.is_empty());
    out
}

/// One statement that only reads.
pub(crate) fn reads(sql: &str) -> bool {
    let words = words(sql.trim().trim_end_matches(';'));
    let first = words.first().map_or("", String::as_str);
    let into = words.iter().any(|w| w == "INTO" || w == ";");
    ["SELECT", "VALUES", "TABLE"].contains(&first) && !into
}

/// Why `sql` deserves a question first: it removes things, or changes every
/// row of a table.
pub fn dangerous(sql: &str) -> Option<&'static str> {
    words(sql).split(|w| w == ";").find_map(|statement| {
        let has = |w: &str| statement.iter().any(|s| s == w);
        match statement.first().map_or("", String::as_str) {
            "DROP" => Some("This removes it for good."),
            "TRUNCATE" => Some("This empties the table."),
            "DELETE" if !has("WHERE") => Some("Without WHERE this deletes every row."),
            "UPDATE" if !has("WHERE") => Some("Without WHERE this changes every row."),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(name(Engine::MySql, "a`b"), "`a``b`");
        assert_eq!(name(Engine::Postgres, "a\"b"), "\"a\"\"b\"");
        assert_eq!(value(Engine::Sqlite, Some("it's")), "'it''s'");
        let hex = value(Engine::MySql, Some("\\'"));
        assert_eq!(hex, "CONVERT(0x5c27 USING utf8mb4)");
        assert_eq!(value(Engine::MySql, None), "NULL");
    }

    #[test]
    fn the_statement_at_the_cursor() {
        let sql = "select ';' as a;\n\n-- note; x\nselect 2 ;\n do $$ a; b $$; \n";
        let at = |text: &str| {
            let i = sql.find(text).unwrap();
            let r = statement_at(sql, i);
            sql[r].to_string()
        };
        assert_eq!(at("as a"), "select ';' as a");
        assert_eq!(at("\n\n--"), "select ';' as a", "right after it");
        assert_eq!(at("select 2"), "-- note; x\nselect 2");
        assert_eq!(at("b $$"), "do $$ a; b $$");
        assert_eq!(at("\n").len(), 15);
        assert_eq!(statement_at(" -- only a note", 3), 0..0);
        assert_eq!(statement_at("", 0), 0..0);
        assert_eq!(statement_at("\n\nselect 1", 0), 2..10, "the first one");
    }

    #[test]
    fn what_needs_a_question() {
        for sql in [
            "drop table a",
            "select 1; DELETE from a",
            "update a set b = 'where'",
            "delete from a -- where x",
            "/* x */ truncate a",
        ] {
            assert!(dangerous(sql).is_some(), "{sql}");
        }
        for sql in [
            "select 'drop table a'",
            "delete from a where b=1",
            "update a set b=1\nwhere c",
            "create table dropped(a int)",
        ] {
            assert!(dangerous(sql).is_none(), "{sql}");
        }
        assert!(reads(" select 1 ; ") && !reads("select 1; select 2"));
        assert!(!reads(
            "with a as (delete from b returning *) select * from a"
        ));
    }
}
