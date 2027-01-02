//! Notices files that other programs make or remove in the folders open in the
//! explorer. Folders are compared by time every moment: that needs no limits
//! raised, works on network drives, and closed folders cost nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crossbeam_channel::{Receiver, RecvTimeoutError};

/// Time between two looks.
const POLL: Duration = Duration::from_millis(500);

/// Tells whether the listing of a folder may have changed: its own time, and
/// that of its `.gitignore`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp(Option<SystemTime>, Option<SystemTime>);

impl Stamp {
    /// Of `dir` now. Take it before reading the folder, so that a change in
    /// between is noticed later.
    pub fn of(dir: &Path) -> Self {
        let time = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        Self(time(dir), time(&dir.join(".gitignore")))
    }
}

/// Folders, as they were when they were read.
pub type Folders = Vec<(PathBuf, Stamp)>;

/// Calls `changed` when one of the latest folders received is no longer as it
/// was, until the sender is gone.
pub fn run(folders: &Receiver<Folders>, mut changed: impl FnMut()) {
    let mut now = Folders::new();
    loop {
        match folders.recv_timeout(POLL) {
            Ok(new) => now = new,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if now.iter().any(|(dir, was)| Stamp::of(dir) != *was) {
                    changed();
                }
            }
        }
    }
}
