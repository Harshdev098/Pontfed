//! Small shared helpers.

use std::path::Path;

use anyhow::{Context, Result};

pub fn read_invite(data: &Path) -> Result<String> {
    let path = data.join("invite.txt");
    std::fs::read_to_string(&path)
        .with_context(|| format!("{} not found: is `pontfed-devnet` running?", path.display()))
        .map(|s| s.trim().to_string())
}

/// `60000 sat`, or `59.5 sat` when msats do not divide evenly.
pub fn sats(msat: u64) -> String {
    if msat % 1000 == 0 {
        format!("{} sat", msat / 1000)
    } else {
        format!("{}.{:03} sat", msat / 1000, msat % 1000)
    }
}
