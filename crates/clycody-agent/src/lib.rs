//! clycody-agent: Local agent drivers, context manifest builder, secret redaction and command sandbox.
//!
//! See `docs/architecture.md` for crate boundaries. Only the
//! [`driver`] interface is defined; no agent is started yet.

use clycody_core as _;

pub mod context;
pub mod driver;
pub mod redact;
pub mod sandbox;
