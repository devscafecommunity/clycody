//! What a tunnel carries.

use std::fmt;
use std::str::FromStr;

/// Ports sent through a server. All listen on the loopback address only.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Forward {
    /// `port` here reaches `target`, as the server sees it.
    Local {
        /// Port on this machine.
        port: u16,
        /// `host:port`.
        target: String,
    },
    /// `port` on the server reaches `target`, as this machine sees it.
    Remote {
        /// Port on the server.
        port: u16,
        /// `host:port`.
        target: String,
    },
    /// A SOCKS proxy on this port: everything goes through the server.
    Socks(u16),
}

fn port(text: &str) -> Result<u16, String> {
    let n = text.parse().ok().filter(|n| *n > 0);
    n.ok_or_else(|| format!("{text} is not a port"))
}

/// `5432`, `8080:5432` or `8080:host:5432`.
fn route(text: &str) -> Result<(u16, String), String> {
    let parts: Vec<&str> = text.split(':').collect();
    let (from, host, to) = match parts[..] {
        [p] => (p, "localhost", p),
        [from, to] => (from, "localhost", to),
        [from, host, to] => (from, host, to),
        _ => return Err("use port, port:port or port:host:port".into()),
    };
    let good = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
    if host.is_empty() || host.starts_with('-') || !host.chars().all(good) {
        return Err(format!("{host} is not a host"));
    }
    Ok((port(from)?, format!("{host}:{}", port(to)?)))
}

impl FromStr for Forward {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        match words[..] {
            ["socks", p] => Ok(Self::Socks(port(p)?)),
            ["remote", r] => route(r).map(|(port, target)| Self::Remote { port, target }),
            [r] => route(r).map(|(port, target)| Self::Local { port, target }),
            _ => Err("like 5432, 8080:db:5432, socks 1080 or remote 9000:3000".into()),
        }
    }
}

impl fmt::Display for Forward {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local { port, target } => write!(f, "{port}:{target}"),
            Self::Remote { port, target } => write!(f, "remote {port}:{target}"),
            Self::Socks(port) => write!(f, "socks {port}"),
        }
    }
}

impl Forward {
    /// Arguments for `ssh`.
    pub(crate) fn args(&self) -> [String; 2] {
        match self {
            Self::Local { port, target } => ["-L".into(), format!("127.0.0.1:{port}:{target}")],
            Self::Remote { port, target } => ["-R".into(), format!("127.0.0.1:{port}:{target}")],
            Self::Socks(port) => ["-D".into(), format!("127.0.0.1:{port}")],
        }
    }

    /// For people: where it starts and where it leads.
    pub fn describe(&self) -> String {
        match self {
            Self::Local { port, target } => format!("localhost:{port} → {target}"),
            Self::Remote { port, target } => format!("{target} ← port {port} of the server"),
            Self::Socks(port) => format!("SOCKS proxy on localhost:{port}"),
        }
    }

    /// The port, for a short label.
    pub fn short(&self) -> String {
        match self {
            Self::Local { port, .. } => format!(":{port}"),
            Self::Remote { port, .. } => format!("←{port}"),
            Self::Socks(port) => format!("socks:{port}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_typed() {
        for (text, want) in [
            ("5432", "5432:localhost:5432"),
            ("8080:80", "8080:localhost:80"),
            (" 8080:db.lan:5432 ", "8080:db.lan:5432"),
            ("socks  1080", "socks 1080"),
            ("remote 9000:3000", "remote 9000:localhost:3000"),
        ] {
            let f: Forward = text.parse().unwrap();
            assert_eq!(f.to_string(), want);
            assert_eq!(want.parse::<Forward>().unwrap(), f);
        }
        for bad in [
            "", "0", "x", "1:2:3:4", "70000", "1:-o:2", "1::2", "socks", "a b c",
        ] {
            assert!(bad.parse::<Forward>().is_err(), "{bad}");
        }
    }
}
