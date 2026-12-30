//! clycody — CLI code IDE.
//!
//! Composition root: parses flags, resolves workspace trust, merges config,
//! spawns the tokio runtime + UI thread and coordinates shutdown.
//! See `docs/cli-lifecycle.md`. Scaffold only — no logic yet.

// Pin the crate graph until each crate is wired in.
use clycody_agent as _;
use clycody_core as _;
use clycody_layout as _;
use clycody_lsp as _;
use clycody_syntax as _;
use clycody_tui as _;

mod config;
mod shutdown;
mod trust;

fn main() {
    println!("clycody {} (scaffold)", env!("CARGO_PKG_VERSION"));
}
