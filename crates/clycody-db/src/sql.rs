//! Pieces of SQL.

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

/// Words of `sql` in upper case, without comments and quoted text.
fn words(sql: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let (c, next) = (chars[i], chars.get(i + 1));
        let end: Option<&[char]> = match (c, next) {
            ('-', Some('-')) | ('#', _) => Some(&['\n']),
            ('/', Some('*')) => Some(&['*', '/']),
            ('\'', _) => Some(&['\'']),
            ('"', _) => Some(&['"']),
            ('`', _) => Some(&['`']),
            _ => None,
        };
        if let Some(end) = end {
            i += 1;
            while i < chars.len() && !chars[i..].starts_with(end) {
                i += 1;
            }
            i += end.len();
            out.push(String::new());
            continue;
        }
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
