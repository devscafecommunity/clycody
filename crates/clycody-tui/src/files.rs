//! Creating, renaming and deleting files, from the explorer or the palette.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use clycody_core::DocId;
use clycody_layout::{Key, TabId};
use clycody_lsp::LspCommand;

use crate::app::{App, Focus};
use crate::input::KeyInput;
use crate::prompt::{LineInput, Prompt, Purpose};

/// Moves `path` to the system's trash.
pub(crate) fn trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

/// `path` with `old` replaced by `new` at its start, if it is there.
pub(crate) fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    // Joining an empty path would add a trailing slash.
    Some(if rest.as_os_str().is_empty() {
        new.to_path_buf()
    } else {
        new.join(rest)
    })
}

/// Absolute path for `text` typed relative to `root`. It must stay inside.
fn resolve(root: &Path, text: &str) -> Result<PathBuf, String> {
    let rel = Path::new(text.trim());
    if rel.as_os_str().is_empty() {
        return Err("type a name".into());
    }
    let inside = rel
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    let path: PathBuf = root.join(rel).components().collect();
    if !inside || path == root {
        return Err("the path must be inside the workspace".into());
    }
    // A link on the way could still lead outside.
    let parent = path.ancestors().skip(1).find_map(|p| p.canonicalize().ok());
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if !parent.is_some_and(|p| p.starts_with(root)) {
        return Err("the path leads outside the workspace".into());
    }
    if fs::symlink_metadata(&path).is_ok() {
        return Err("it already exists".into());
    }
    Ok(path)
}

fn create(path: &Path, folder: bool) -> io::Result<()> {
    if folder {
        return fs::create_dir_all(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::File::create_new(path).map(drop)
}

fn rename(old: &Path, new: &Path) -> io::Result<()> {
    if new.starts_with(old) {
        return Err(io::Error::other("a folder cannot move into itself"));
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(old, new)
}

impl App {
    /// The path file actions work on: the explorer's selection when it has
    /// focus, else the active file.
    fn file_target(&self) -> Option<PathBuf> {
        if self.focus == Focus::Explorer {
            return self
                .explorer
                .rows
                .get(self.explorer.selected)
                .map(|n| n.path.clone());
        }
        let (_, _, doc) = self.active_editor()?;
        Some(self.docs.get(&doc)?.path()?.to_path_buf())
    }

    /// Relative path with a trailing slash of the folder new files go to.
    fn new_file_folder(&self) -> String {
        let target = self.file_target();
        let folder = target
            .as_deref()
            .and_then(|p| if p.is_dir() { Some(p) } else { p.parent() });
        match folder.and_then(|p| p.strip_prefix(&self.root).ok()) {
            Some(rel) if !rel.as_os_str().is_empty() => format!("{}/", rel.display()),
            _ => String::new(),
        }
    }

    pub(crate) fn open_prompt(
        &mut self,
        purpose: Purpose,
        title: String,
        input: Option<LineInput>,
        note: &str,
    ) {
        self.hover = None;
        self.completion = None;
        self.prompt = Some(Prompt {
            purpose,
            title,
            input,
            note: note.into(),
            failed: false,
            rect: Default::default(),
        });
    }

    /// Asks for the name of a new file or folder.
    pub(crate) fn ask_create(&mut self, folder: bool) {
        let at = self.new_file_folder();
        let (title, note) = if folder {
            (" New Folder ", "Enter creates it · Esc cancels")
        } else {
            (
                " New File ",
                "Enter creates it, with missing folders · end with / for a folder",
            )
        };
        let input = LineInput::new(at.clone(), at.len());
        self.open_prompt(Purpose::Create { folder }, title.into(), Some(input), note);
    }

    /// Asks for the new path of the current target.
    pub(crate) fn ask_rename(&mut self) {
        let Some(path) = self.file_target() else {
            return self.info("Nothing to rename");
        };
        if !path.starts_with(&self.root) {
            return self.warn("Only files in the workspace can be renamed");
        }
        let rel = self.relative(&path);
        // The cursor goes after the name, before the extension.
        let ext = path
            .extension()
            .filter(|_| !path.is_dir())
            .map_or(0, |e| e.len() + 1);
        let input = LineInput::new(rel.clone(), rel.len().saturating_sub(ext));
        self.open_prompt(
            Purpose::Rename(path),
            " Rename or Move ".into(),
            Some(input),
            "Enter renames · change the folder to move it",
        );
    }

    /// Asks before moving the current target to the trash.
    pub(crate) fn ask_delete(&mut self) {
        let Some(path) = self.file_target() else {
            return self.info("Nothing to delete");
        };
        if !path.starts_with(&self.root) {
            return self.warn("Only files in the workspace can be deleted");
        }
        let unsaved = self
            .docs_under(&path)
            .into_iter()
            .filter(|d| self.docs[d].is_dirty())
            .count();
        let what = if path.is_dir() { "folder " } else { "" };
        let lost = match unsaved {
            0 => "",
            _ => " and discard its unsaved changes",
        };
        let title = format!(" Move {what}{} to the trash{lost}? ", self.relative(&path));
        self.open_prompt(Purpose::Delete(path), title, None, "Enter: yes · Esc: no");
    }

    /// Handles a key while a prompt is open.
    pub(crate) fn prompt_key(&mut self, key: KeyInput) {
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        match key.chord.key {
            Key::Esc => self.prompt = None,
            Key::Enter => self.answer_prompt(),
            Key::Char('v') if key.chord.mods.ctrl => {
                let text = self.clipboard.clone();
                self.prompt_paste(&text);
            }
            _ => {
                let edited = prompt.input.as_mut().is_some_and(|i| i.key(key));
                prompt.failed &= !edited;
            }
        }
    }

    /// Pastes into the prompt.
    pub(crate) fn prompt_paste(&mut self, text: &str) {
        if let Some(input) = self.prompt.as_mut().and_then(|p| p.input.as_mut()) {
            input.insert(text);
        }
    }

    fn answer_prompt(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let typed = prompt.input.as_ref().map_or("", LineInput::text);
        let done = match &prompt.purpose {
            Purpose::Create { folder } => self.create_path(typed, *folder),
            Purpose::Rename(old) => self.rename_path(old, typed),
            Purpose::Delete(path) => self.delete_path(path),
            Purpose::Commit => self.commit(typed),
            Purpose::AddDatabase => self.add_database(typed),
            Purpose::DbPassword(target) => self.db_password(target, typed),
            Purpose::DbQuery(target, schema, true) => self.db_query_sure(target, schema),
            Purpose::DbQuery(target, schema, false) => self.db_query(target, schema, typed, false),
            Purpose::DbCell(target, what) => self.db_set(target, what, Some(typed)),
            Purpose::DbNull(target, what) => self.db_set(target, what, None),
            Purpose::DbDelete(target, what) => self.db_delete(target, what),
            Purpose::DockerRemove(verb, ids) => {
                self.docker_act(*verb, ids.clone());
                Ok(())
            }
            Purpose::AddServer => self.add_server(typed),
            Purpose::AddTunnel(host) => self.add_tunnel(host, typed),
        };
        if let Err(e) = done {
            // Keep what was typed, so it can be corrected.
            self.prompt = Some(Prompt {
                note: e,
                failed: true,
                ..prompt
            });
        }
    }

    fn create_path(&mut self, text: &str, folder: bool) -> Result<(), String> {
        let folder = folder || text.trim_end().ends_with('/');
        let path = resolve(&self.root, text)?;
        create(&path, folder).map_err(|e| e.to_string())?;
        self.explorer.refresh();
        if folder {
            self.explorer.reveal(&path);
        } else {
            self.files_changed(|files, rel| files.push(rel), &path);
            self.open_path(&path)?;
        }
        self.info(format!("Created {}", self.relative(&path)));
        Ok(())
    }

    fn rename_path(&mut self, old: &Path, text: &str) -> Result<(), String> {
        if Path::new(text.trim()) == Path::new(&self.relative(old)) {
            return Ok(());
        }
        let new = resolve(&self.root, text)?;
        let docs = self.docs_under(old);
        rename(old, &new).map_err(|e| e.to_string())?;
        for doc in docs {
            self.rebind(doc, old, &new);
        }
        self.nav_moved(old, &new);
        self.explorer.path_moved(old, &new);
        self.explorer.reveal(&new);
        for file in self.files.iter_mut().chain(&mut self.bulk_files) {
            if let Some(path) = moved(&self.root.join(&*file), old, &new) {
                let rel = path.strip_prefix(&self.root).unwrap_or(&path);
                *file = rel.to_string_lossy().replace('\\', "/");
            }
        }
        self.files.sort();
        self.bulk_files.sort();
        self.info(format!(
            "Renamed {} to {}",
            self.relative(old),
            self.relative(&new)
        ));
        Ok(())
    }

    fn delete_path(&mut self, path: &Path) -> Result<(), String> {
        let docs = self.docs_under(path);
        (self.trash)(path).map_err(|e| format!("could not move it to the trash: {e}"))?;
        let tabs: Vec<_> = self
            .ws
            .tabs()
            .filter(|(_, t)| t.content.doc().is_some_and(|d| docs.contains(&d)))
            .map(|(pane, t)| (pane, t.id))
            .collect();
        for (pane, tab) in tabs {
            self.discard_tab(pane, tab);
        }
        self.explorer.refresh();
        let root = self.root.clone();
        for list in [&mut self.files, &mut self.bulk_files] {
            list.retain(|f| !root.join(f).starts_with(path));
        }
        self.info(format!("Moved {} to the trash", self.relative(path)));
        Ok(())
    }

    /// Updates the file index for `path`.
    fn files_changed(&mut self, change: impl FnOnce(&mut Vec<String>, String), path: &Path) {
        let rel = self.relative(path).replace('\\', "/");
        change(&mut self.files, rel);
        self.files.sort();
    }

    /// Open documents at `path` or inside it.
    fn docs_under(&self, path: &Path) -> Vec<DocId> {
        self.docs
            .iter()
            .filter(|(_, b)| b.path().is_some_and(|p| p.starts_with(path)))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Points an open document at its new place, keeping text and undo.
    fn rebind(&mut self, doc: DocId, old: &Path, new: &Path) {
        let path = self.docs.get(&doc).and_then(|b| b.path());
        let Some(path) = path.and_then(|p| moved(p, old, new)) else {
            return;
        };
        self.lsp_request(doc, |path, _| LspCommand::DidClose { path });
        self.lsp_pending.remove(&doc);
        self.diagnostics.remove(&doc);
        if let Some(buf) = self.docs.get_mut(&doc) {
            buf.set_path(path);
        }
        // The new name may mean another language.
        self.attach_language(doc);
    }

    /// Closes `tab` without asking about unsaved changes.
    fn discard_tab(&mut self, pane: clycody_layout::PaneId, tab: TabId) {
        // Closing an editor also closes its previews.
        if self.ws.tabs().any(|(_, t)| t.id == tab) {
            self.arm_close(tab);
            self.close_tab(pane, tab);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_stay_inside() {
        let d = std::env::temp_dir().join(format!("clycody-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("ws/src")).unwrap();
        let root = d.join("ws");
        assert_eq!(resolve(&root, " a b.rs ").unwrap(), root.join("a b.rs"));
        assert_eq!(resolve(&root, "./x/y/").unwrap(), root.join("x/y"));
        for (text, why) in [
            ("", "type a name"),
            ("  ", "type a name"),
            (".", "inside"),
            ("../x", "inside"),
            ("src/../../x", "inside"),
            ("/etc/x", "inside"),
            ("src", "exists"),
        ] {
            let e = resolve(&root, text).unwrap_err();
            assert!(e.contains(why), "{text}: {e}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&d, root.join("out")).unwrap();
            assert!(resolve(&root, "out/x").unwrap_err().contains("outside"));
            std::os::unix::fs::symlink("nowhere", root.join("broken")).unwrap();
            assert!(resolve(&root, "broken").unwrap_err().contains("exists"));
        }
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn moved_paths() {
        let m = |p: &str| moved(Path::new(p), Path::new("/a/b"), Path::new("/c"));
        assert_eq!(m("/a/b").unwrap().to_str(), Some("/c"));
        assert_eq!(m("/a/b/x/y"), Some("/c/x/y".into()));
        assert_eq!(m("/a/bc"), None);
    }
}
