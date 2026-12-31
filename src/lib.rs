//! TaxPatcher core engine.
//!
//! Every module in this crate is deterministic and offline. Nothing here opens a socket,
//! executes imported content or touches a protected process. The policy that enforces
//! those boundaries is [`policy`]; it is not optional and has no bypass.

#![deny(unsafe_op_in_unsafe_fn)]

pub mod agent;
pub mod bench;
pub mod broker;
pub mod compat;
pub mod dbupdate;
pub mod engine;
pub mod etw;
pub mod games;
pub mod ini;
pub mod model;
pub mod patch;
pub mod policy;
pub mod scan;
pub mod upscale;
pub mod vault;

pub const PRODUCT: &str = "TaxPatcher";
pub const RELEASE: &str = "v1.0.0 Genesis";

/// Compiled package version, as recorded in transaction journals and benchmark records.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
