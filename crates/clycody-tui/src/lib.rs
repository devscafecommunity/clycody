//! clycody-tui: ratatui + crossterm frontend.
//!
//! - [`input`] normalizes crossterm events into backend-independent input.
//! - [`app`] owns editor state and handles input (no terminal access — fully testable).
//! - [`nav`] adds code navigation to it: definitions, references, hover, bottom panel.
//! - [`files`] creates, renames and deletes files, asking through a [`prompt`].
//! - [`bars`] places scrollbars and the minimap.
//! - [`find`] finds and replaces in a file, [`search`] looks in the whole workspace.
//! - [`search_ui`] is the tab that shows what it found.
//! - [`sessions`] runs terminals and agent CLIs in the bottom panel (through the UI loop).
//! - [`view`] renders an [`app::App`] into a ratatui buffer.
//! - [`ui_loop`] wires the terminal reader thread, frame pacing and rendering.
//!
//! See `docs/architecture.md`.

pub mod app;
pub mod appearance;
pub mod arrange;
pub mod autoclose;
pub mod autosave;
pub mod bars;
pub mod center;
pub mod clipboard;
pub mod completion;
pub mod db_ui;
pub mod docker_ui;
pub mod editor;
pub mod explorer;
pub mod files;
pub mod find;
pub mod folding;
pub mod format;
pub mod git_ui;
pub mod input;
pub mod list;
pub mod magic;
pub mod markdown;
pub mod nav;
pub mod preview;
pub mod prompt;
pub mod quick;
pub mod reload;
pub mod runcode;
pub mod search;
pub mod search_ui;
pub mod sessions;
pub mod settings_ui;
pub mod structure;
pub mod terminal;
pub mod theme;
pub mod tunnels;
pub mod ui_loop;
pub mod view;
pub mod walk;
pub mod watch;
pub mod words;

#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod autoclose_tests;
#[cfg(test)]
mod autosave_tests;
#[cfg(test)]
mod bars_tests;
#[cfg(test)]
mod center_tests;
#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod docker_tests;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod format_tests;
#[cfg(test)]
mod git_tests;
#[cfg(test)]
mod magic_tests;
#[cfg(test)]
mod reload_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod sessions_tests;
#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tunnels_tests;
#[cfg(test)]
mod words_tests;

pub use app::App;
pub use ui_loop::run;
