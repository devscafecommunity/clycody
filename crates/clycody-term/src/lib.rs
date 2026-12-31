//! clycody-term: the integrated terminal.
//!
//! - [`Emulator`] turns a program's output into a screen grid (pure, no I/O),
//!   answers the queries programs send to their terminal, and encodes keys,
//!   pastes and mouse events the way the program asked for.
//! - [`PtyManager`] runs programs on pseudo-terminals, on its own threads,
//!   and reports their output through a callback, like `clycody-lsp` does
//!   for language servers.
//!
//! Only `clycody-tui` draws the grid; this crate never touches the user's
//! terminal.

mod emulator;
mod keys;
mod pty;

pub use emulator::{Cell, Color, Emulator};
pub use keys::{MouseButton, MouseEvent};
pub use pty::{PtyManager, SpawnSpec, TermEvent, find_program};

/// Identifies one terminal session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TermId(pub u64);

#[cfg(test)]
mod tests;
