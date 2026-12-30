//! clycody-core: Text buffers, document versions, undo groups and the patch/hunk engine. Pure Rust: no tokio, no terminal, no LSP.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

pub mod buffer;
pub mod edit;
pub mod fold;
pub mod patch;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-core");
    }
}
