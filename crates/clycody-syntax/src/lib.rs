//! clycody-syntax: tree-sitter integration: incremental parses, highlight spans, fold regions and symbol outlines.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

use clycody_core as _;

pub mod folding;
pub mod highlight;
pub mod outline;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-syntax");
    }
}
