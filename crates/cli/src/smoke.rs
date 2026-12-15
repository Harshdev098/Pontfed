//! M0. Funder locks ecash in an escrow contract, the funder signs a release and
//! the recipient redeems it. No Pontmore, no operator: just the module client.

use std::path::Path;

use anyhow::Result;
use escrow_adapter::{NewEscrow, Wallet};

use crate::util::{read_invite, sats};

const AMOUNT_MSAT: u64 = 60_000_000;
const ARBITER_FEE_MSAT: u64 = 500_000;

pub async fn run(data: &Path) -> Result<()> {
    println!("EXPERIMENTAL smoke test. Local test federation, no real money.\n");
    let invite = read_invite(data)?;
    let dir = data.join("smoke");
    // a fresh wallet every run: the federation is in-memory and restarts empty
    let _ = std::fs::remove_dir_all(&dir);
    let funder = Wallet::open(&dir.join("funder"), &invite).await?;
    let recipient = Wallet::open(&dir.join("recipient"), &invite).await?;
    let arbiter = Wallet::open(&dir.join("arbiter"), &invite).await?;
    funder.wait_for_federation_time().await?;
    println!("federation {}", funder.federation_id());

    funder.faucet(100_000).await?;
    let before = funder.balance_msat().await?;
    println!("funder    balance {}  (from the test faucet)", sats(before));
    println!(
        "recipient balance {}",
        sats(recipient.balance_msat().await?)
    );

    let fees = funder.fee_quote(AMOUNT_MSAT, 1).await?;
    println!(
        "creating an escrow of {}: escrow fee {}, all fees on top of the amount {}",
        sats(AMOUNT_MSAT),
        sats(fees.escrow_fee_msat),
        sats(fees.total_fee_msat)
    );
    let now = funder.federation_time().await?;
    let created = funder
        .create_escrow(NewEscrow {
            recipient_key: recipient.escrow_pubkey()?,
            arbiter_key: arbiter.escrow_pubkey()?,
            arbiter_fee_msat: ARBITER_FEE_MSAT,
            fee_keys: vec![arbiter.arbiter_fee_pubkey()?],
            amount_msat: AMOUNT_MSAT,
            timeout_at: now + 3_600,
            resolution_period_secs: 600,
        })
        .await?;
    let contract = funder
        .contract(&created.escrow_id)
        .await?
        .expect("contract exists");
    println!("escrow {} is {:?}", created.escrow_id, contract.status);
    let after_lock = funder.balance_msat().await?;
    println!(
        "funder    balance {}  (locked {} and paid fees {})",
        sats(after_lock),
        sats(AMOUNT_MSAT),
        sats(before - after_lock - AMOUNT_MSAT)
    );

    let signature = funder.sign_release(&created.escrow_id).await?;
    println!("funder signed a release (bearer signature, sent privately in the demo)");
    let received = recipient.release(&created.escrow_id, &signature).await?;
    let contract = funder
        .contract(&created.escrow_id)
        .await?
        .expect("contract exists");
    println!("escrow is now {:?}", contract.status);
    println!(
        "recipient balance {}  (received {}, the rest of {} went to mint fees)",
        sats(recipient.balance_msat().await?),
        sats(received),
        sats(AMOUNT_MSAT)
    );
    println!("\nOK: ecash moved funder -> escrow -> recipient.");
    funder.shutdown().await;
    recipient.shutdown().await;
    arbiter.shutdown().await;
    Ok(())
}
