//! Small shared helpers.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use escrow_adapter::Wallet;

pub fn read_invite(data: &Path) -> Result<String> {
    let path = data.join("invite.txt");
    std::fs::read_to_string(&path)
        .with_context(|| format!("{} not found: is `pontfed-devnet` running?", path.display()))
        .map(|s| s.trim().to_string())
}

/// `60000 sat`, or `59.5 sat` when msats do not divide evenly.
pub fn sats(msat: u64) -> String {
    let (whole, fraction) = (msat / 1000, msat % 1000);
    if fraction == 0 {
        format!("{whole} sat")
    } else {
        format!("{whole}.{fraction:03} sat")
    }
}

pub fn now() -> u64 {
    operator::now()
}

/// `+42s` relative to a start time.
pub fn rel(at: u64, start: u64) -> String {
    format!("{:+}s", at as i64 - start as i64)
}

/// Waits for a wall-clock time, printing a countdown every ten seconds.
pub async fn wait_wall(label: &str, target: u64) {
    let mut last = u64::MAX;
    while now() < target {
        let left = target - now();
        if last == u64::MAX || last >= left + 10 {
            println!("  ... waiting {left}s for {label}");
            last = left;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Waits for the federation clock, which moves in one-minute steps.
pub async fn wait_federation(label: &str, wallet: &Wallet, target: u64) -> Result<()> {
    let mut last = u64::MAX;
    loop {
        let fed = wallet.federation_time().await?;
        if fed >= target {
            return Ok(());
        }
        let left = target - fed;
        if last == u64::MAX || last >= left + 10 {
            println!("  ... federation clock is {left}s short of {label}");
            last = left;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
