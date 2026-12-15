//! EXPERIMENTAL operator: a web service, a watcher, and the demo arbiter.
//!
//! The federation is the source of truth for money. This service reads it and
//! mirrors what it sees into the Pontmore chain. It never holds user funds.

pub mod api;
mod policy;
mod quote;
mod service;
mod store;
mod watcher;

pub use quote::{Quote, verify_quote};
pub use service::{Config, Operator, serve};
pub use watcher::watch;

/// Limits the schema declares for contracts the operator will secure.
pub const TIMEOUT_MAX_AFTER_CONFIRM_SECS: u64 = 3_600;
pub const RESOLUTION_MIN_SECS: u64 = 600;
pub const RESOLUTION_MAX_SECS: u64 = 86_400;
pub const AMOUNT_MIN_SATS: u64 = 1_000;
pub const AMOUNT_MAX_SATS: u64 = 1_000_000;

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `fedimint:<federation_id>:<escrow_id>`, the opaque evidence of `core/secure`.
pub fn reference(federation_id: &str, escrow_id: &str) -> String {
    format!("fedimint:{federation_id}:{escrow_id}")
}

/// Splits `fedimint:<federation_id>:<escrow_id>`.
pub fn parse_reference(reference: &str) -> Option<(String, String)> {
    let mut parts = reference.split(':');
    let (scheme, fed, escrow) = (parts.next()?, parts.next()?, parts.next()?);
    (scheme == "fedimint" && parts.next().is_none()).then(|| (fed.to_string(), escrow.to_string()))
}
