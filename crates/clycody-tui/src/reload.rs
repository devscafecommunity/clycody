//! Reloading the active tab: as if it was closed and opened again, in the
//! same place.

use clycody_core::{DocId, DocumentBuffer};
use clycody_layout::{TabContent, TabId};
use clycody_lsp::LspCommand;
use clycody_term::TermId;

use crate::app::App;
use crate::format::minimal;

impl App {
    /// Reloads the active tab.
    pub(crate) fn reload_tab(&mut self) {
        let Some((tab, content)) = self.ws.active_tab().map(|t| (t.id, t.content)) else {
            return self.info("No tab open");
        };
        match content {
            TabContent::Document(doc) | TabContent::Preview(doc) => self.reload_doc(tab, doc),
            TabContent::Session(n) => {
                let running = self.running_agent(content);
                let why = running.map(|name| format!("{name} is still running"));
                if why.is_none_or(|why| self.confirm_reload(tab, &why)) {
                    self.restart_session(tab, TermId(n));
                }
            }
            // The list is made again in every frame.
            TabContent::Agents => {}
            TabContent::Git => self.git_refresh(),
            TabContent::Search => self.start_search(),
            TabContent::Tunnels => self.read_servers(),
            TabContent::Docker => self.docker_refresh(),
            TabContent::Databases => self.db_reload_all(),
        }
    }

    /// Reads the file of `doc` again. Undo brings back what it replaced.
    fn reload_doc(&mut self, tab: TabId, doc: DocId) {
        let Some(buf) = self.docs.get(&doc) else {
            return;
        };
        let name = self.display_path(doc);
        let Some(path) = buf.path().filter(|p| p.exists()).map(|p| p.to_path_buf()) else {
            return self.warn(format!("{name} is not on disk"));
        };
        let disk = match DocumentBuffer::open(doc, path) {
            Ok(disk) => disk,
            Err(e) => return self.warn(format!("{name}: {e}")),
        };
        let (same, dirty) = (disk.rope() == buf.rope(), buf.is_dirty());
        let old: Vec<char> = buf.rope().chars().collect();
        let why = format!("{name} has unsaved changes");
        if !same && dirty && !self.confirm_reload(tab, &why) {
            return;
        }
        if !same {
            let new: Vec<char> = disk.rope().chars().collect();
            let cursor = self.views.get(&tab).map_or(0, |v| v.sel.head);
            self.apply_change(tab, doc, minimal(&old, &new, cursor), false);
            if let Some(v) = self.views.get_mut(&tab) {
                v.reveal = false;
            }
        }
        if let Some(buf) = self.docs.get_mut(&doc) {
            buf.mark_read(&disk);
        }
        // The language server starts afresh too.
        self.lsp_pending.remove(&doc);
        self.diagnostics.remove(&doc);
        self.lsp_request(doc, |path, _| LspCommand::DidClose { path });
        self.attach_language(doc);
        self.git_refresh();
        self.info(format!("Reloaded {name}"));
    }
}
