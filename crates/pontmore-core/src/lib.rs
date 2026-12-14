//! EXPERIMENTAL. Pontmore events and the PIP-02 v2 + `pontmore/swap@1` chain
//! validator. No Fedimint and no network in here: give it signed events, get a
//! report back.

pub mod action;
pub mod agent;
pub mod chain;
pub mod commitment;
pub mod descriptor;
mod event;
pub mod root;

pub const KIND_AGENT: u16 = 30360;
pub const KIND_DESCRIPTOR: u16 = 30361;
pub const KIND_ROOT: u16 = 7300;
pub const KIND_ACTION: u16 = 7301;
pub const PROFILE: &str = "pontmore/swap@1";
pub const ESCROW_TYPE: &str = "fedimint_escrow";
pub const NETWORK: &str = "fedimint";

/// Why something was refused. The message is meant to be read by a person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub String);

pub type Result<T> = std::result::Result<T, Invalid>;

/// `ensure!(condition, "message {}", arg)`, returning [`Invalid`].
macro_rules! ensure {
    ($cond:expr, $($msg:tt)*) => {
        if !$cond {
            return Err($crate::Invalid(format!($($msg)*)));
        }
    };
}
pub(crate) use ensure;

pub(crate) fn invalid(msg: impl std::fmt::Display) -> Invalid {
    Invalid(msg.to_string())
}
