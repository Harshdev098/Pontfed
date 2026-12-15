//! Watches the federation and mirrors what it sees into the Pontmore chain.
//! The federation decides about money; the operator only records it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use escrow_adapter::Status;
use nostr::EventId;
use pontmore_core::action::{Action, Effect};
use pontmore_core::chain::{Phase, Report};

use crate::policy;
use crate::service::{Operator, short};

pub async fn watch(op: Arc<Operator>) {
    let mut last_error = std::collections::BTreeMap::new();
    loop {
        let todo: Vec<(String, String)> = {
            let store = op.store.lock().await;
            store
                .data
                .registrations
                .iter()
                .map(|(c, r)| (c.clone(), r.escrow_id.clone()))
                .collect()
        };
        for (coord, escrow_id) in todo {
            let Ok(coord_id) = EventId::from_hex(&coord) else {
                continue;
            };
            match op.reconcile(coord_id, &escrow_id).await {
                Ok(()) => {
                    last_error.remove(&coord);
                }
                Err(e) => {
                    // print each distinct problem once, not every two seconds
                    let text = format!("{e:#}");
                    if last_error.insert(coord.clone(), text.clone()) != Some(text.clone()) {
                        println!("[operator] {}: {text}", short(coord_id));
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

impl Operator {
    async fn reconcile(&self, coord: EventId, escrow_id: &str) -> Result<()> {
        let report = self.relay.chain(coord).await?.validate()?;
        if report.forked {
            anyhow::bail!("the chain is forked: frozen, the operator posts nothing");
        }
        let Some(contract) = self.wallet.contract(escrow_id).await? else {
            return Ok(());
        };
        match contract.status {
            Status::Active | Status::Split => {}
            Status::Released => {
                self.mirror(
                    coord,
                    &report,
                    Effect::AuthorizeSettlement,
                    Action::Settle,
                    Phase::SettlementAuthorized,
                )
                .await?;
            }
            Status::Refunded => {
                self.mirror(
                    coord,
                    &report,
                    Effect::AuthorizeRefund,
                    Action::Refund,
                    Phase::RefundAuthorized,
                )
                .await?;
            }
            Status::Disputed => self.rule(coord, escrow_id, &report).await?,
        }
        if matches!(contract.status, Status::Released | Status::Refunded) {
            self.claim_fee(escrow_id).await;
        }
        Ok(())
    }

    /// The contract is final on the federation. Record it, if the chain allows.
    async fn mirror(
        &self,
        coord: EventId,
        report: &Report,
        effect: Effect,
        final_action: Action,
        wanted: Phase,
    ) -> Result<()> {
        let state = &report.state;
        if state.is_terminal() {
            return Ok(());
        }
        if state.disputed {
            // a dispute was opened after the money moved: the resolver closes it
            // with the effect that matches what the federation already did
            println!(
                "[operator] {}: federation is final, resolving the open dispute ({effect:?})",
                short(coord)
            );
            let action = Action::ResolveDispute {
                policy: policy::POLICY_ID.into(),
                effect,
            };
            self.act(coord, report, &self.resolver, action, vec![])
                .await?;
        } else if state.phase == wanted {
            println!(
                "[operator] {}: federation is final, posting {}",
                short(coord),
                final_action.name()
            );
            self.act(coord, report, &self.escrow, final_action, vec![])
                .await?;
        } else {
            anyhow::bail!(
                "the federation is final but the chain is {}; no action can mirror that",
                state.label()
            );
        }
        Ok(())
    }

    /// The contract is disputed on the federation: the operator is the arbiter.
    async fn rule(&self, coord: EventId, escrow_id: &str, report: &Report) -> Result<()> {
        let ruling = policy::ruling(&report.state);
        let effect = policy::effect(ruling);
        if report.state.disputed {
            println!(
                "[operator] {}: dispute, placeholder policy rules {ruling:?}",
                short(coord)
            );
            let action = Action::ResolveDispute {
                policy: policy::POLICY_ID.into(),
                effect,
            };
            self.act(coord, report, &self.resolver, action, vec![])
                .await?;
        } else if report.state.phase != Phase::RefundAuthorized
            || ruling != escrow_adapter::Ruling::Refund
        {
            anyhow::bail!(
                "the contract is disputed but the chain is {}: waiting for core/open_dispute",
                report.state.label()
            );
        } else {
            println!(
                "[operator] {}: refund already authorised on the chain, ruling Refund",
                short(coord)
            );
        }
        let signature = self.wallet.sign_ruling(escrow_id, ruling).await?;
        self.wallet
            .submit_ruling(escrow_id, ruling, &signature)
            .await
    }

    /// The arbiter fee is paid into a claim pool like everyone else's share.
    async fn claim_fee(&self, escrow_id: &str) {
        let Ok(pool) = self.wallet.claim_pool(escrow_id).await else {
            return;
        };
        let Ok(mine) = self.wallet.arbiter_fee_pubkey() else {
            return;
        };
        if pool.iter().any(|(key, _)| *key == mine) {
            match self.wallet.claim(escrow_id).await {
                Ok(msat) => println!("[operator] claimed the arbiter fee ({} msat)", msat),
                Err(e) => println!("[operator] could not claim the arbiter fee: {e:#}"),
            }
        }
    }
}
