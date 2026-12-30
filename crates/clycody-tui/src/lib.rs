//! clycody-tui: ratatui + crossterm frontend: terminal reader thread, frame-paced UI loop, AppEvent/IoCommand channels, diff review UI.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

use clycody_core as _;
use clycody_layout as _;
use crossterm as _;
use ratatui as _;

pub mod event;
pub mod terminal;
pub mod ui_loop;
pub mod view;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-tui");
    }
}
