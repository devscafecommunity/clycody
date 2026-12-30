//! clycody-lsp: Async LSP client: JSON-RPC framing, server lifecycle, debounced didChange, version-tagged diagnostics.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

use clycody_core as _;

pub mod client;
pub mod diagnostics;
pub mod transport;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-lsp");
    }
}
