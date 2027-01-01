//! Saving files by themselves, shortly after the last key.

use std::time::{Duration, Instant};

use clycody_core::DocId;

use crate::app::App;

/// Pause in typing before a file is saved.
const PAUSE: Duration = Duration::from_millis(500);

impl App {
    /// `doc` was edited: saves it once there is a pause.
    pub(crate) fn plan_autosave(&mut self, doc: DocId) {
        let file = self.docs.get(&doc).is_some_and(|b| b.path().is_some());
        if file && self.settings().files.auto_save {
            self.autosaves.insert(doc, Instant::now() + PAUSE);
        }
    }

    /// When the next file is saved.
    pub(crate) fn autosave_deadline(&self) -> Option<Instant> {
        self.autosaves.values().min().copied()
    }

    /// Saves what is due at `now`. Returns whether anything was.
    pub(crate) fn autosave_tick(&mut self, now: Instant) -> bool {
        let due = self.autosaves.iter().filter(|(_, t)| **t <= now);
        let due: Vec<DocId> = due.map(|(d, _)| *d).collect();
        for doc in &due {
            self.autosave(*doc);
        }
        !due.is_empty()
    }

    /// Saves `doc` now if that was planned: before it is closed, say.
    pub(crate) fn autosave(&mut self, doc: DocId) {
        if self.autosaves.remove(&doc).is_none() || !self.settings().files.auto_save {
            return;
        }
        let Some(buf) = self.docs.get(&doc).filter(|b| b.is_dirty()) else {
            return;
        };
        if buf.changed_on_disk() {
            let name = self.display_path(doc);
            return self.warn(format!(
                "{name} changed on disk, not saved: Ctrl+S writes over it, Ctrl+T L reads it"
            ));
        }
        if let Err(e) = self.write(doc) {
            self.warn(format!("Auto save failed: {e}"));
        }
    }

    /// Saves every file that was going to be.
    pub(crate) fn autosave_all(&mut self) {
        let all: Vec<DocId> = self.autosaves.keys().copied().collect();
        for doc in all {
            self.autosave(doc);
        }
    }
}
