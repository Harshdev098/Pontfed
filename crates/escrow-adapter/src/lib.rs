//! EXPERIMENTAL. The only crate that touches the Fedimint escrow client API.
//! The rest of the workspace sees plain strings, integers and the small types
//! below, so moving to Fedimint v0.14.0 is a change in this file.
//!
//! Amounts are msats. Keys are 33-byte compressed hex: the escrow contract hash
//! covers all 33 bytes, so keys are never passed around x-only.

mod check;

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use fedimint_client::module_init::ClientModuleInitRegistry;
use fedimint_client::secret::{PlainRootSecretStrategy, RootSecretStrategy};
use fedimint_client::transaction::TransactionBuilder;
use fedimint_client::{Account, Client, ClientHandleArc, OperationId, RootSecret};
use fedimint_connectors::ConnectorRegistry;
use fedimint_core::Amount;
use fedimint_core::db::Database;
use fedimint_core::invite_code::InviteCode;
use fedimint_core::module::registry::ModuleDecoderRegistry;
use fedimint_core::secp256k1::PublicKey;
use fedimint_core::secp256k1::schnorr::Signature;
use fedimint_dummy_client::{DummyClientInit, DummyClientModule};
use fedimint_escrow_client::input::EscrowInputSMState;
use fedimint_escrow_client::{EscrowClientInit, EscrowClientModule};
use fedimint_escrow_common::{EscrowContract, EscrowId, EscrowStatus, FallbackPolicy, Outcome};
use fedimint_escrow_reader::EscrowReader;
use fedimint_mint_client::MintClientInit;
use futures::StreamExt;
use serde::{Deserialize, Serialize};

pub use check::{Expected, mismatches};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Disputed,
    Released,
    Refunded,
    Split,
}

/// What the federation says about one contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractView {
    pub escrow_id: String,
    pub federation_id: String,
    pub funder_key: String,
    pub recipient_key: String,
    pub arbiter_key: String,
    pub fee_keys: Vec<String>,
    pub amount_msat: u64,
    pub arbiter_fee_msat: u64,
    pub timeout: u64,
    pub resolution_period: u64,
    pub fallback: String,
    pub status: Status,
    /// Set while disputed.
    pub resolve_by: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ruling {
    Release,
    Refund,
}

impl From<Ruling> for Outcome {
    fn from(r: Ruling) -> Self {
        match r {
            Ruling::Release => Outcome::Release,
            Ruling::Refund => Outcome::Refund,
        }
    }
}

pub struct NewEscrow {
    pub recipient_key: String,
    pub arbiter_key: String,
    pub arbiter_fee_msat: u64,
    pub fee_keys: Vec<String>,
    pub amount_msat: u64,
    /// Unix time (federation clock) at which the contract timeout should fall.
    pub timeout_at: u64,
    pub resolution_period_secs: u64,
}

pub struct Created {
    pub escrow_id: String,
    pub timeout: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct Fees {
    /// The federation's escrow fee, charged once at creation.
    pub escrow_fee_msat: u64,
    /// Everything on top of the amount, mint fees on notes included.
    pub total_fee_msat: u64,
}

fn view(c: &EscrowContract) -> ContractView {
    let (status, resolve_by) = match &c.status {
        EscrowStatus::Active => (Status::Active, None),
        EscrowStatus::Disputed { resolve_by, .. } => (Status::Disputed, Some(*resolve_by)),
        EscrowStatus::Released(_) => (Status::Released, None),
        EscrowStatus::Refunded(_) => (Status::Refunded, None),
        EscrowStatus::Split(_) => (Status::Split, None),
    };
    ContractView {
        escrow_id: c.escrow_id.to_string(),
        federation_id: c.federation_id.to_string(),
        funder_key: c.funder_key.to_string(),
        recipient_key: c.recipient_key.to_string(),
        arbiter_key: c.arbiter_key.to_string(),
        fee_keys: c.arbiter_fee_key.iter().map(|k| k.to_string()).collect(),
        amount_msat: c.amount.msats,
        arbiter_fee_msat: c.arbiter_fee.msats,
        timeout: c.timeout,
        resolution_period: c.resolution_period,
        fallback: match c.default_fallback {
            FallbackPolicy::Refund => "refund",
            FallbackPolicy::Split { .. } => "split",
            FallbackPolicy::SwapArbiter { .. } => "swap_arbiter",
        }
        .into(),
        status,
        resolve_by,
    }
}

fn key(hex: &str) -> Result<PublicKey> {
    PublicKey::from_str(hex).with_context(|| format!("bad public key {hex}"))
}

fn id(escrow_id: &str) -> Result<EscrowId> {
    EscrowId::from_str(escrow_id)
}

pub struct Wallet {
    client: ClientHandleArc,
}

impl Wallet {
    /// Opens the client database in `dir`, joining the federation on first use.
    pub async fn open(dir: &Path, invite: &str) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let invite = InviteCode::from_str(invite).context("bad invite code")?;
        let redb = fedimint_cursed_redb::MemAndRedb::new(dir.join("fedimint.redb")).await?;
        let db = Database::new(redb, ModuleDecoderRegistry::default());
        let mut builder = Client::builder().await;
        let mut inits = ClientModuleInitRegistry::new();
        inits.attach(MintClientInit);
        inits.attach(DummyClientInit);
        inits.attach(EscrowClientInit);
        builder.with_module_inits(inits);
        let secret = Client::load_or_generate_client_secret(&db).await;
        let root =
            RootSecret::StandardDoubleDerive(PlainRootSecretStrategy::to_root_secret(&secret));
        let connectors = ConnectorRegistry::build_from_client_env().bind().await;
        let client = if Client::is_initialized(&db).await {
            builder.open(connectors, db, root).await?
        } else {
            builder
                .preview(connectors, &invite)
                .await?
                .join(db, root)
                .await?
        };
        Ok(Self {
            client: Arc::new(client),
        })
    }

    pub async fn shutdown(self) {
        if let Ok(client) = Arc::try_unwrap(self.client) {
            client.shutdown().await;
        }
    }

    fn escrow(
        &self,
    ) -> Result<fedimint_client::module::ClientModuleInstance<'_, EscrowClientModule>> {
        Ok(self.client.get_first_module::<EscrowClientModule>()?)
    }

    pub fn federation_id(&self) -> String {
        self.client.federation_id().to_string()
    }

    pub async fn balance_msat(&self) -> Result<u64> {
        Ok(self
            .client
            .get_balance_for_btc(Account::Primary)
            .await?
            .msats)
    }

    /// Test faucet. The dummy module accepts inputs from nobody, so this
    /// creates ecash out of thin air. It exists only on a test federation.
    pub async fn faucet(&self, sats: u64) -> Result<()> {
        let dummy = self.client.get_first_module::<DummyClientModule>()?;
        let input = dummy.create_input(Amount::from_sats(sats));
        let op = OperationId::new_random();
        let range = self
            .client
            .finalize_and_submit_transaction(
                op,
                "pontfed test faucet",
                |_| (),
                TransactionBuilder::new(Account::Primary).with_inputs(input),
            )
            .await?;
        self.client
            .await_primary_bitcoin_module_outputs(op, range.into_iter().collect())
            .await?;
        Ok(())
    }

    /// The default Fedimint client keys are used for the parties in v1. They are
    /// reused across escrows, which links them (see the README).
    pub fn escrow_pubkey(&self) -> Result<String> {
        Ok(self.escrow()?.escrow_pubkey().to_string())
    }

    pub fn arbiter_fee_pubkey(&self) -> Result<String> {
        Ok(self.escrow()?.arbiter_fee_pubkey().to_string())
    }

    /// Federation time: the guardians' consensus clock, in whole minutes.
    pub async fn federation_time(&self) -> Result<u64> {
        self.escrow()?.federation_unix_time().await
    }

    pub async fn wait_for_federation_time(&self) -> Result<()> {
        for _ in 0..120 {
            if self.federation_time().await.unwrap_or(0) > 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        bail!("the federation never published a time")
    }

    pub async fn fee_quote(&self, amount_msat: u64, fee_keys: usize) -> Result<Fees> {
        let q = self
            .escrow()?
            .get_escrow_fee_quote(Amount::from_msats(amount_msat), 3 + fee_keys)
            .await?;
        Ok(Fees {
            escrow_fee_msat: q.escrow_fee.msats,
            total_fee_msat: q.total_fee.msats,
        })
    }

    pub async fn create_escrow(&self, new: NewEscrow) -> Result<Created> {
        let escrow = self.escrow()?;
        let now = escrow.federation_unix_time().await?;
        let timeout = Duration::from_secs(
            new.timeout_at
                .checked_sub(now)
                .filter(|s| *s > 0)
                .ok_or_else(|| anyhow!("the requested timeout is already in the past"))?,
        );
        let fee_keys = new
            .fee_keys
            .iter()
            .map(|k| key(k))
            .collect::<Result<Vec<_>>>()?;
        let created = escrow
            .create_escrow(
                None,
                key(&new.recipient_key)?,
                key(&new.arbiter_key)?,
                Amount::from_msats(new.arbiter_fee_msat),
                Amount::from_msats(new.amount_msat),
                timeout,
                fee_keys,
                Duration::from_secs(new.resolution_period_secs),
                FallbackPolicy::Refund,
            )
            .await?;
        let mut states = escrow
            .subscribe_escrow_creation(created.operation_id)
            .await?
            .into_stream();
        while let Some(state) = states.next().await {
            let text = format!("{state:?}");
            if text.starts_with("Failed") {
                bail!("escrow creation failed: {text}");
            }
            if text == "Active" {
                return Ok(Created {
                    escrow_id: created.escrow_id.to_string(),
                    timeout: created.timeout,
                });
            }
        }
        bail!("escrow creation stream ended early")
    }

    pub async fn contract(&self, escrow_id: &str) -> Result<Option<ContractView>> {
        Ok(self
            .escrow()?
            .get_contract(id(escrow_id)?)
            .await?
            .map(|c| view(&c)))
    }

    /// `(key, msat)` entries still waiting to be claimed.
    pub async fn claim_pool(&self, escrow_id: &str) -> Result<Vec<(String, u64)>> {
        let pool = self.escrow()?.get_claim_pool(id(escrow_id)?).await?;
        Ok(pool
            .map(|p| {
                p.claimer
                    .into_iter()
                    .map(|(k, a)| (k.to_string(), a.msats))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The funder's release signature. It is a bearer authorisation until the
    /// contract leaves Active, so only ever send it privately.
    pub async fn sign_release(&self, escrow_id: &str) -> Result<String> {
        let sig = self
            .escrow()?
            .sign_resolution_message(id(escrow_id)?, Outcome::Release)
            .await?;
        Ok(sig.to_string())
    }

    /// The arbiter's signed ruling (this client's escrow key must be the
    /// contract's arbiter key).
    pub async fn sign_ruling(&self, escrow_id: &str, ruling: Ruling) -> Result<String> {
        let sig = self
            .escrow()?
            .sign_resolution_message(id(escrow_id)?, ruling.into())
            .await?;
        Ok(sig.to_string())
    }

    /// Recipient submits the funder's release. Waits until the ecash arrived.
    pub async fn release(&self, escrow_id: &str, signature: &str) -> Result<u64> {
        let before = self.balance_msat().await?;
        let sig = Signature::from_str(signature).context("bad release signature")?;
        let op = self
            .escrow()?
            .resolve_escrow(id(escrow_id)?, sig, None)
            .await?;
        self.wait_resolution(op).await?;
        // The stream reports Released when the transaction is accepted, before
        // the new notes are spendable. See docs/findings.md.
        self.wait_balance_above(before).await
    }

    pub async fn engage_arbiter(&self, escrow_id: &str) -> Result<()> {
        let op = self.escrow()?.engage_arbiter(id(escrow_id)?, None).await?;
        self.wait_resolution(op).await
    }

    pub async fn submit_ruling(
        &self,
        escrow_id: &str,
        ruling: Ruling,
        signature: &str,
    ) -> Result<()> {
        let sig = Signature::from_str(signature).context("bad ruling signature")?;
        let op = self
            .escrow()?
            .submit_arbiter_decision(id(escrow_id)?, ruling.into(), sig, None)
            .await?;
        self.wait_resolution(op).await
    }

    pub async fn trigger_fallback(&self, escrow_id: &str) -> Result<()> {
        let op = self
            .escrow()?
            .trigger_fallback(id(escrow_id)?, None)
            .await?;
        self.wait_resolution(op).await
    }

    /// Claims this client's entry of the claim pool and waits for the ecash.
    /// Returns the msats the wallet gained.
    pub async fn claim(&self, escrow_id: &str) -> Result<u64> {
        let before = self.balance_msat().await?;
        let escrow = self.escrow()?;
        let op = escrow.claim_payout(id(escrow_id)?, None).await?;
        let mut states = escrow.subscribe_claim_payout(op).await?.into_stream();
        while let Some(state) = states.next().await {
            match state {
                EscrowInputSMState::Claimed => {
                    return Ok(self.balance_msat().await?.saturating_sub(before));
                }
                EscrowInputSMState::Failed { reason } => bail!("claim failed: {reason}"),
                _ => {}
            }
        }
        bail!("claim stream ended early")
    }

    async fn wait_resolution(&self, op: OperationId) -> Result<()> {
        let mut states = self
            .escrow()?
            .subscribe_escrow_resolution(op)
            .await?
            .into_stream();
        while let Some(state) = states.next().await {
            match state {
                EscrowInputSMState::Failed { reason } => bail!("federation refused: {reason}"),
                EscrowInputSMState::Pending => {}
                _ => return Ok(()),
            }
        }
        bail!("resolution stream ended early")
    }

    async fn wait_balance_above(&self, before: u64) -> Result<u64> {
        for _ in 0..120 {
            let now = self.balance_msat().await?;
            if now > before {
                return Ok(now - before);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        bail!("the ecash did not arrive in the wallet")
    }
}

/// Read-only view of a federation: no wallet, no database, cannot spend.
pub struct Reader {
    inner: EscrowReader,
}

impl Reader {
    pub async fn connect(invite: &str) -> Result<Self> {
        let invite = InviteCode::from_str(invite).context("bad invite code")?;
        Ok(Self {
            inner: EscrowReader::connect(&invite).await?,
        })
    }

    pub fn federation_id(&self) -> String {
        self.inner.federation_id().to_string()
    }

    pub async fn contract(&self, escrow_id: &str) -> Result<Option<ContractView>> {
        Ok(self.inner.contract(id(escrow_id)?).await?.map(|c| view(&c)))
    }
}
