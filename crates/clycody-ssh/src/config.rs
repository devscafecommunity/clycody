//! Names in the user's SSH configuration.

use std::fs;
use std::path::{Path, PathBuf};

/// Files included by files included by files…
const MAX_DEPTH: usize = 8;

/// A server of the configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Host {
    /// What to call it.
    pub name: String,
    /// Where it is, if the configuration says: `user@address:port`.
    pub address: String,
}

#[derive(Default)]
struct Block {
    names: Vec<String>,
    user: String,
    address: String,
    port: String,
}

/// Servers named in the configuration at `path`, in order. Patterns
/// (`Host *`) are settings, not servers.
pub fn hosts(path: &Path) -> Vec<Host> {
    let mut blocks = vec![Block::default()];
    read(path, path.parent().unwrap_or(path), 0, &mut blocks);
    let mut out: Vec<Host> = Vec::new();
    for b in &blocks {
        for name in &b.names {
            if out.iter().any(|h| h.name == *name) || crate::parse_host(name).is_err() {
                continue;
            }
            let mut address = b.address.replace("%h", name);
            if !b.user.is_empty() {
                let host = if address.is_empty() { name } else { &address };
                address = format!("{}@{host}", b.user);
            }
            if !b.port.is_empty() && b.port != "22" {
                let host = if address.is_empty() { name } else { &address };
                address = format!("{host}:{}", b.port);
            }
            out.push(Host {
                name: name.clone(),
                address,
            });
        }
    }
    out
}

fn read(path: &Path, base: &Path, depth: usize, blocks: &mut Vec<Block>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    for line in text.lines().map(str::trim) {
        // `Key value` or `Key=value`.
        let Some((key, value)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        let value = value.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
        let word = value.trim().trim_matches('"').to_string();
        let Some(block) = blocks.last_mut() else {
            return;
        };
        // The first value counts, as for ssh.
        let set = |to: &mut String| {
            if to.is_empty() {
                *to = word.clone();
            }
        };
        match key.to_ascii_lowercase().as_str() {
            "host" => blocks.push(Block {
                names: value
                    .split_whitespace()
                    .map(|n| n.trim_matches('"').to_string())
                    .filter(|n| !n.contains(['*', '?', '!']))
                    .collect(),
                ..Block::default()
            }),
            "match" => blocks.push(Block::default()),
            "hostname" => set(&mut block.address),
            "user" => set(&mut block.user),
            "port" => set(&mut block.port),
            "include" if depth < MAX_DEPTH => {
                for file in value.split_whitespace().flat_map(|p| expand(p, base)) {
                    read(&file, base, depth + 1, blocks);
                }
            }
            _ => {}
        }
    }
}

/// Files `pattern` stands for; `*` only in the last part.
fn expand(pattern: &str, base: &Path) -> Vec<PathBuf> {
    let pattern = pattern.trim_matches('"');
    let path = match pattern.strip_prefix("~/") {
        Some(rest) => base.parent().unwrap_or(base).join(rest),
        None => base.join(pattern),
    };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let Some((start, end)) = name.split_once('*') else {
        return vec![path];
    };
    let fits = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end)
    };
    let entries = path.parent().and_then(|d| fs::read_dir(d).ok());
    let mut all: Vec<PathBuf> = entries
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(fits)
        .collect();
    all.sort();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_with_their_addresses() {
        let d = std::env::temp_dir().join(format!("clycody-sshconf-{}", std::process::id()));
        fs::create_dir_all(d.join("conf.d")).unwrap();
        let text = "Include conf.d/*.conf\n# Host no\nHost prod www\n  HostName %h.example.com\n  \
                    User me\nHost *\n  User all\nhost=box\n\tPort = 2222\nHost prod\n  User late\n\
                    Match host x\n  User y\nHost plain -bad\n";
        fs::write(d.join("config"), text).unwrap();
        fs::write(d.join("conf.d/a.conf"), "Host inc\n HostName 10.0.0.1\n").unwrap();
        let got: Vec<_> = hosts(&d.join("config"))
            .into_iter()
            .map(|h| (h.name, h.address))
            .collect();
        let want = [
            ("inc", "10.0.0.1"),
            ("prod", "me@prod.example.com"),
            ("www", "me@www.example.com"),
            ("box", "box:2222"),
            ("plain", ""),
        ];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        fs::remove_dir_all(&d).unwrap();
        assert!(hosts(&d.join("config")).is_empty());
    }
}
