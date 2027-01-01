//! Where a database is.

use std::fmt;
use std::path::Path;

/// Kind of database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    /// MySQL or MariaDB.
    MySql,
    /// PostgreSQL.
    Postgres,
    /// SQLite, in a file.
    Sqlite,
}

/// A database, without its password.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    /// Kind.
    pub engine: Engine,
    /// User; empty in SQLite.
    pub user: String,
    /// Port; 0 in SQLite.
    pub port: u16,
    /// Name of the database, which may be empty; in SQLite, the file.
    pub database: String,
}

const SCHEMES: [(&str, Engine, u16); 5] = [
    ("mysql://", Engine::MySql, 3306),
    ("mariadb://", Engine::MySql, 3306),
    ("postgres://", Engine::Postgres, 5432),
    ("postgresql://", Engine::Postgres, 5432),
    ("sqlite://", Engine::Sqlite, 0),
];

/// `%40` is `@`.
fn decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let hex = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok());
        let byte = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
        match byte.filter(|_| b == b'%') {
            Some(byte) => {
                out.push(byte);
                rest = &tail[2..];
            }
            None => {
                out.push(b);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Target {
    /// Reads `mysql://user:password@127.0.0.1:3306/database`, the same with
    /// `postgres://`, or the path of an SQLite file (in `root`, if it is
    /// relative). The password is returned apart.
    pub fn parse(text: &str, root: &Path) -> Result<(Self, Option<String>), String> {
        let text = text.trim();
        let scheme = SCHEMES.iter().find(|s| text.starts_with(s.0));
        let Some(&(prefix, engine, default)) = scheme else {
            return match text {
                "" => Err("type an address".into()),
                t if t.contains("://") => Err("use mysql://, postgres:// or a file".into()),
                file => Self::file(file, root),
            };
        };
        let rest = &text[prefix.len()..];
        if engine == Engine::Sqlite {
            return Self::file(rest, root);
        }
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        let (login, place) = rest.rsplit_once('@').unwrap_or(("", rest));
        let (user, password) = match login.split_once(':') {
            Some((user, password)) => (user, Some(decode(password))),
            None => (login, None),
        };
        let (host, database) = place.split_once('/').unwrap_or((place, ""));
        let (host, port) = match host.rsplit_once(':') {
            Some((host, port)) => {
                let port = port.parse().map_err(|_| format!("{port} is not a port"))?;
                (host, port)
            }
            None => (host, default),
        };
        if !["", "localhost", "127.0.0.1"].contains(&host) {
            return Err(format!(
                "{host} is another machine: make a tunnel to it and use 127.0.0.1"
            ));
        }
        let user = match user {
            "" if engine == Engine::MySql => "root".into(),
            "" => "postgres".into(),
            user => decode(user),
        };
        let target = Self {
            engine,
            user,
            port,
            database: decode(database),
        };
        Ok((target, password))
    }

    fn file(path: &str, root: &Path) -> Result<(Self, Option<String>), String> {
        let path = root.join(path);
        // Opening one that is not there would make it.
        if !path.is_file() {
            return Err(format!("{} does not exist", path.display()));
        }
        let target = Self {
            engine: Engine::Sqlite,
            user: String::new(),
            port: 0,
            database: path.to_string_lossy().into_owned(),
        };
        Ok((target, None))
    }

    /// Short name.
    pub fn name(&self) -> String {
        match (self.engine, self.database.as_str()) {
            (Engine::Sqlite, path) => {
                let name = Path::new(path).file_name();
                name.map_or_else(|| path.into(), |n| n.to_string_lossy().into_owned())
            }
            (_, "") => format!("{}@{}", self.user, self.port),
            (_, name) => name.into(),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = match self.engine {
            Engine::MySql => "mysql",
            Engine::Postgres => "postgres",
            Engine::Sqlite => return write!(f, "sqlite://{}", self.database),
        };
        let (user, database) = (encode(&self.user), encode(&self.database));
        write!(f, "{scheme}://{user}@127.0.0.1:{}/{database}", self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let root = std::env::temp_dir();
        let parse = |t: &str| Target::parse(t, &root);
        let (t, p) = parse("mysql://me:a%40b:c@localhost:3307/shop?x=1").unwrap();
        assert_eq!(
            (t.user.as_str(), t.port, p.as_deref()),
            ("me", 3307, Some("a@b:c"))
        );
        assert_eq!(t.to_string(), "mysql://me@127.0.0.1:3307/shop");
        assert_eq!(parse(&t.to_string()).unwrap(), (t, None));
        let (t, _) = parse("postgresql://127.0.0.1").unwrap();
        assert_eq!(
            (t.user.as_str(), t.port, t.database.as_str()),
            ("postgres", 5432, "")
        );
        assert!(
            parse("mysql://db.example.com/x")
                .unwrap_err()
                .contains("tunnel")
        );
        for bad in ["", "redis://x", "mysql://h:port/x", "no-such-file.db"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
