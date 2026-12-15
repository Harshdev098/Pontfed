//! Steps both parties share.

use std::time::Duration;

use anyhow::{Result, bail};
use escrow_adapter::{Status, Wallet};
use nostr::EventId;
use pontmore_core::action::{self, Action, Evidence};
use pontmore_core::chain::Report;

use crate::ctx::Actor;
use crate::util::{now, sats};

impl Actor {
    /// Posts one action after the current tip of `report`.
    pub async fn post(
        &self,
        root: EventId,
        tip: EventId,
        action: Action,
        evidence: &[Evidence],
    ) -> Result<nostr::Event> {
        let event = action::build(&self.keys, root, tip, &action, evidence, now())?;
        self.relay.publish(&event).await?;
        println!("  posted {} ({})", action.name(), &event.id.to_hex()[..8]);
        Ok(event)
    }
}

/// The escrow id a coordination was secured with, read from `core/secure`.
pub fn secured_escrow(report: &Report) -> Option<(String, String)> {
    report
        .state
        .secure_evidence
        .iter()
        .find_map(|e| operator::parse_reference(&e.value))
}

/// Waits until the contract is final on the federation, then claims this
/// wallet's entry of the claim pool, if there is one.
pub async fn claim(wallet: &Wallet, escrow_id: &str, wait_secs: u64) -> Result<()> {
    let deadline = now() + wait_secs;
    loop {
        match wallet.contract(escrow_id).await?.map(|c| c.status) {
            Some(Status::Released | Status::Refunded | Status::Split) => break,
            _ if now() >= deadline => bail!("the contract did not reach a ruling in {wait_secs}s"),
            _ => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
    let mine = wallet.escrow_pubkey()?;
    let pool = wallet.claim_pool(escrow_id).await?;
    let Some((_, owed)) = pool.iter().find(|(k, _)| *k == mine) else {
        println!("  nothing to claim: no claim-pool entry for this wallet");
        return Ok(());
    };
    println!(
        "  claim pool entry: {} (the arbiter fee is already deducted)",
        sats(*owed)
    );
    let before = wallet.balance_msat().await?;
    let got = wallet.claim(escrow_id).await?;
    println!(
        "  claimed: wallet {} -> {} (+{})",
        sats(before),
        sats(wallet.balance_msat().await?),
        sats(got)
    );
    Ok(())
}
