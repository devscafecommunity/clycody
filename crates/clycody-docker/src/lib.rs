//! Docker through the `docker` program the user has, so contexts, remote
//! hosts and logins are theirs. Every call blocks, so it belongs on a worker
//! thread.

use std::io::ErrorKind;
use std::process::{Command, Stdio};

/// Everything the tab lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Containers, those of a Compose project together.
    pub containers: Vec<Container>,
    /// Images.
    pub images: Vec<Image>,
    /// Names of the volumes.
    pub volumes: Vec<String>,
}

/// A container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Image it runs.
    pub image: String,
    /// It is running (or paused, or restarting).
    pub running: bool,
    /// `Up 2 hours (healthy)`, `Exited (0) 3 days ago`.
    pub status: String,
    /// Published ports: `8080→80`.
    pub ports: String,
    /// Compose project; empty without one.
    pub project: String,
}

/// An image.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Image {
    /// Id.
    pub id: String,
    /// `repository:tag`; the id if it has no name.
    pub name: String,
    /// Size, for people.
    pub size: String,
}

/// What can be done to things.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Verb {
    /// Start containers.
    Start,
    /// Stop containers.
    Stop,
    /// Restart containers.
    Restart,
    /// Remove stopped containers.
    Remove,
    /// Remove an image.
    RemoveImage,
    /// Remove a volume and the data in it.
    RemoveVolume,
}

impl Verb {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Start => &["start"],
            Self::Stop => &["stop"],
            Self::Restart => &["restart"],
            Self::Remove => &["rm"],
            Self::RemoveImage => &["rmi"],
            Self::RemoveVolume => &["volume", "rm"],
        }
    }

    /// What is going on meanwhile.
    pub fn doing(self) -> &'static str {
        match self {
            Self::Start => "starting…",
            Self::Stop => "stopping…",
            Self::Restart => "restarting…",
            _ => "removing…",
        }
    }
}

const FIELDS: &str = "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Ports}}\t\
                      {{.Label \"com.docker.compose.project\"}}";

/// Reads everything.
pub fn snapshot() -> Result<Snapshot, String> {
    let containers = docker(&["ps", "-a", "--no-trunc", "--format", FIELDS])?;
    let format = "{{.ID}}\t{{.Repository}}:{{.Tag}}\t{{.Size}}";
    let images = docker(&["images", "--format", format])?;
    let volumes = docker(&["volume", "ls", "-q"])?;
    Ok(Snapshot {
        containers: parse_containers(&containers),
        images: images.lines().filter_map(parse_image).collect(),
        volumes: volumes.lines().map(str::to_string).collect(),
    })
}

/// Does `verb` to `targets` (ids, or names of volumes).
pub fn act(verb: Verb, targets: &[String]) -> Result<(), String> {
    let mut args = verb.args().to_vec();
    args.push("--");
    args.extend(targets.iter().map(String::as_str));
    docker(&args).map(drop)
}

/// Arguments that follow the log of container `id`.
pub fn logs_args(id: &str) -> Vec<String> {
    ["logs", "-f", "--tail", "500", id].map(String::from).into()
}

/// Arguments for a shell in container `id`: bash if it has it.
pub fn shell_args(id: &str) -> Vec<String> {
    let shell = "command -v bash >/dev/null && exec bash || exec sh";
    ["exec", "-it", id, "sh", "-c", shell]
        .map(String::from)
        .into()
}

fn docker(args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("docker");
    command.args(args).stdin(Stdio::null());
    let out = command.output().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "docker is not installed".to_string(),
        _ => format!("docker: {e}"),
    })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(error_line(&String::from_utf8_lossy(&out.stderr)))
}

/// What went wrong, without what docker puts around it.
fn error_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or("docker failed");
    let line = line
        .strip_prefix("Error response from daemon: ")
        .unwrap_or(line);
    line.to_string()
}

fn parse_containers(text: &str) -> Vec<Container> {
    let mut all: Vec<Container> = text.lines().filter_map(parse_container).collect();
    // Projects first; then the ones on their own.
    all.sort_by(|a, b| {
        let key = |c: &Container| (c.project.is_empty(), c.project.clone(), c.name.clone());
        key(a).cmp(&key(b))
    });
    all
}

fn parse_container(line: &str) -> Option<Container> {
    let mut f = line.split('\t').map(str::to_string);
    let (id, name, image) = (f.next()?, f.next()?, f.next()?);
    let (state, status, ports) = (f.next()?, f.next()?, f.next()?);
    Some(Container {
        id,
        name,
        // An image whose name went to a newer one.
        image: match image.strip_prefix("sha256:") {
            Some(id) => id.chars().take(12).collect(),
            None => image,
        },
        running: matches!(state.as_str(), "running" | "paused" | "restarting"),
        status,
        ports: short_ports(&ports),
        project: f.next().unwrap_or_default(),
    })
}

/// `0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 443/tcp` is `8080→80`.
fn short_ports(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for part in text.split(", ") {
        let Some((from, to)) = part.split_once("->") else {
            continue;
        };
        let from = from.rsplit(':').next().unwrap_or(from);
        let port = format!("{from}→{}", to.trim_end_matches("/tcp"));
        if !out.contains(&port) {
            out.push(port);
        }
    }
    out.join(" ")
}

fn parse_image(line: &str) -> Option<Image> {
    let mut f = line.split('\t');
    let (id, name, size) = (f.next()?, f.next()?, f.next()?);
    Some(Image {
        id: id.into(),
        name: match name.contains("<none>") {
            true => id.into(),
            false => name.into(),
        },
        size: size.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_by_project() {
        let text = "1\tsolo\tsha256:0123456789abcdef\texited\tExited (0) 2 days ago\t\t\n\
                    2\tweb-php-1\tphp:8\trunning\tUp 2 hours (healthy)\t\
                    0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 443/tcp, 0.0.0.0:53->53/udp\tweb\n\
                    3\tweb-db-1\tmysql\trunning\tUp 2 hours\t3306/tcp\tweb\nbroken\n";
        let all = parse_containers(text);
        let names: Vec<_> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["web-db-1", "web-php-1", "solo"]);
        assert_eq!(all[1].ports, "8080→80 53→53/udp");
        assert!(all[1].running && !all[2].running);
        assert_eq!(all[0].ports, "");
        assert_eq!(all[2].image, "0123456789ab");
    }

    #[test]
    fn images_and_errors() {
        let i = parse_image("abc\t<none>:<none>\t5MB").unwrap();
        assert_eq!(i.name, "abc");
        let e = error_line("\nError response from daemon: conflict: in use\nmore\n");
        assert_eq!(e, "conflict: in use");
    }
}
