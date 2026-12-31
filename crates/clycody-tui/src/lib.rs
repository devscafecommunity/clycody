//! clycody-tui: ratatui + crossterm frontend.
//!
//! - [`input`] normalizes crossterm events into backend-independent input.
//! - [`app`] owns editor state and handles input (no terminal access — fully testable).
//! - [`nav`] adds code navigation to it: definitions, references, hover, bottom panel.
//! - [`sessions`] runs terminals and agent CLIs in the bottom panel (through the UI loop).
//! - [`view`] renders an [`app::App`] into a ratatui buffer.
//! - [`ui_loop`] wires the terminal reader thread, frame pacing and rendering.
//!
//! See `docs/architecture.md`.

pub mod app;
pub mod appearance;
pub mod arrange;
pub mod clipboard;
pub mod completion;
pub mod editor;
pub mod explorer;
pub mod folding;
pub mod input;
pub mod markdown;
pub mod nav;
pub mod preview;
pub mod sessions;
pub mod settings_ui;
pub mod terminal;
pub mod theme;
pub mod ui_loop;
pub mod view;

#[cfg(test)]
mod app_tests;

pub use app::App;
pub use ui_loop::run;
