//! clycody-agent: Local agent drivers, context manifest builder, secret redaction and command sandbox.
//!
//! See `docs/architecture.md` for crate boundaries. Scaffold only — no logic yet.

use clycody_core as _;

pub mod context;
pub mod driver;
pub mod redact;
pub mod sandbox;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_links() {
        assert_eq!(env!("CARGO_PKG_NAME"), "clycody-agent");
    }
}
