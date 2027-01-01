//! SSH servers and tunnels through the `ssh` program the user has, with its
//! keys, agent and configuration. This crate only reads the configuration
//! and builds command lines; it never sees a password.

mod config;
mod forward;

use std::fs;
use std::io;
use std::path::Path;

pub use config::{Host, hosts};
pub use forward::Forward;

/// Printed by `ssh` once it is logged in and its ports are open. Terminals
/// ignore it.
pub const UP: &[u8] = b"\x1b]7711;up\x07";

/// A server, and what to forward through it. Without a forward it is just a
/// server worth remembering.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Saved {
    /// Name in the SSH configuration, or `user@host:port`.
    pub host: String,
    /// The tunnel.
    pub forward: Option<Forward>,
}

/// Checks a server typed by the user.
pub fn parse_host(text: &str) -> Result<String, String> {
    let host = text.trim();
    let bad = |c: char| c.is_whitespace() || c.is_control() || "'\"`$\\;|&<>()#/".contains(c);
    if host.is_empty() {
        return Err("type a server, like me@example.com".into());
    }
    // `-oProxyCommand=…` would be an option to ssh.
    if host.starts_with('-') || host.contains(bad) {
        return Err("a server looks like me@example.com or me@example.com:2222".into());
    }
    if let Some((_, port)) = host.rsplit_once(':') {
        if port.parse::<u16>().is_err() {
            return Err(format!("{port} is not a port"));
        }
    }
    Ok(host.to_string())
}

/// Arguments for `ssh`: a tunnel, or a shell on the server without
/// `forward`. `config` replaces the user's configuration file.
pub fn args(host: &str, forward: Option<&Forward>, config: Option<&Path>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(path) = config {
        out.extend(["-F".into(), path.to_string_lossy().into_owned()]);
    }
    let mut option = |o: &str| out.extend(["-o".to_string(), o.to_string()]);
    option("ServerAliveInterval=15");
    option("ServerAliveCountMax=3");
    option("PermitLocalCommand=yes");
    option("LocalCommand=printf '\\033]7711;up\\007'");
    // A shared connection would skip the command above, and end with its owner.
    option("ControlMaster=no");
    option("ControlPath=none");
    if let Some(f) = forward {
        option("ExitOnForwardFailure=yes");
        out.push("-N".into());
        out.extend(f.args());
    }
    out.push("--".into());
    out.push(match host.contains(':') {
        true => format!("ssh://{host}"),
        false => host.to_string(),
    });
    out
}

/// Reads the saved servers and tunnels: one per line, `host` or
/// `host forward`. Lines it does not understand are skipped.
pub fn load(path: &Path) -> Vec<Saved> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let line = |l: &str| {
        let l = l.trim();
        let (host, forward) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        Some(Saved {
            host: parse_host(host).ok()?,
            forward: match forward.trim() {
                "" => None,
                f => Some(f.parse().ok()?),
            },
        })
    };
    let lines = text.lines().filter(|l| !l.trim_start().starts_with('#'));
    lines.filter_map(line).collect()
}

/// Writes them back.
pub fn store(path: &Path, saved: &[Saved]) -> io::Result<()> {
    let mut text = String::from("# Servers and tunnels of clycody: server [tunnel]\n");
    for s in saved {
        text.push_str(&s.host);
        if let Some(f) = &s.forward {
            text.push_str(&format!(" {f}"));
        }
        text.push('\n');
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Never half a file.
    let new = path.with_extension("new");
    fs::write(&new, text)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_cannot_be_options() {
        assert_eq!(parse_host(" me@a.b:2222 ").unwrap(), "me@a.b:2222");
        for bad in ["", "-oProxyCommand=x", "a b", "a;b", "a:x", "$(a)"] {
            assert!(parse_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn command_lines() {
        let f: Forward = "8080:db:5432".parse().unwrap();
        let a = args("me@a:22", Some(&f), None);
        assert!(a.ends_with(&["--".into(), "ssh://me@a:22".into()]));
        let has = |a: &[String], x: &str| a.iter().any(|i| i == x);
        assert!(has(&a, "-N") && has(&a, "127.0.0.1:8080:db:5432"));
        let a = args("prod", None, Some(Path::new("/c")));
        assert_eq!(a[..2], ["-F", "/c"]);
        assert!(!has(&a, "-N") && a.last().unwrap() == "prod");
    }

    #[test]
    fn saved_ones_come_back() {
        let d = std::env::temp_dir().join(format!("clycody-ssh-{}", std::process::id()));
        let path = d.join("x/tunnels");
        let all = vec![
            Saved {
                host: "prod".into(),
                forward: Some("socks 1080".parse().unwrap()),
            },
            Saved {
                host: "me@a:2222".into(),
                forward: None,
            },
        ];
        store(&path, &all).unwrap();
        assert_eq!(load(&path), all);
        fs::write(&path, "prod what is this\n-x 80\nprod 80\n").unwrap();
        assert_eq!(load(&path).len(), 1);
        fs::remove_dir_all(d).unwrap();
        assert!(load(&path).is_empty());
    }
}
