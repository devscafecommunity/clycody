//! clycody-layout: Binary tiling tree, tabs, docks, mouse hit-testing and keymap resolution. No terminal I/O.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

use clycody_core as _;

pub mod dock;
pub mod hit;
pub mod keymap;
pub mod pane;
pub mod tree;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-layout");
    }
}
