//! The customer: sends simulated fiat, receives bitcoin as ecash.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use escrow_adapter::{Expected, mismatches};
use nostr_io::keys;
use nostr_io::private::{self, Envelope, Message, PrivateTerms};
use operator::api::{QuoteRequest, QuoteResponse};
use operator::{
    RESOLUTION_MAX_SECS, RESOLUTION_MIN_SECS, TIMEOUT_MAX_AFTER_CONFIRM_SECS, verify_quote,
};
use pontmore_core::action::Action;
use pontmore_core::chain::Phase;
use pontmore_core::commitment::Commitment;
use pontmore_core::descriptor;
use pontmore_core::root::{
    self, Bitcoin, Content, Deadlines, Direction, Fiat, PRIVATE_TERMS, Participants, QUOTE, Terms,
};
use pontmore_core::{KIND_DESCRIPTOR, PROFILE};

use crate::common::{claim, secured_escrow};
use crate::ctx::{Actor, Global, parse_root};
use crate::discovery::{discover_agent, http};
use crate::state::{CoordLocal, SavedQuote};
use crate::util::{now, rel, sats, wait_federation, wait_wall};

pub async fn quote(g: &Global, agent: &str, amount_sats: u64) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let agent_pk = keys::parse_pubkey(agent)?;
    println!("discovering the agent's escrow service (PIP-00, PIP-01)");
    let d = discover_agent(&me.relay, g, agent_pk).await?;
    println!(
        "  descriptor ok: fedimint_escrow, schema validated, operator at {}",
        d.operator_url
    );
    println!(
        "  operator escrow key = descriptor publisher = {}",
        &d.info.escrow_pubkey[..8]
    );

    let response: QuoteResponse = http()?
        .post(format!("{}/v1/quotes", d.operator_url))
        .json(&QuoteRequest { amount_sats })
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let (_, quote) = verify_quote(
        &d.descriptor.publisher,
        &response.quote_b64,
        &response.signature,
    )?;
    println!("  quote signature verifies over the exact bytes");

    if quote.amount_msat != amount_sats * 1000 {
        bail!("the quote is for another amount");
    }
    if quote.federation_id != d.info.federation_id || quote.arbiter_key != d.info.arbiter_key {
        bail!("the quote disagrees with /v1/info");
    }
    if quote.valid_until < now() + 60 {
        bail!("the quote is about to expire");
    }
    // joining with the quote's own invite code proves it names that federation
    let wallet = me.wallet(&quote.invite_code).await?;
    if wallet.federation_id() != quote.federation_id {
        bail!("the quote's invite code leads to a different federation");
    }
    println!(
        "quote: {} locked, arbiter fee {} (taken from the amount only if the arbiter rules), valid {}s",
        sats(quote.amount_msat),
        sats(quote.arbiter_fee_msat),
        quote.valid_until - now()
    );
    let mut local = me.local();
    local.quote = Some(SavedQuote {
        agent: agent_pk.to_hex(),
        operator_url: d.operator_url,
        quote_b64: response.quote_b64,
        signature: response.signature,
        info: d.info,
        descriptor: d.descriptor_event,
    });
    me.save(&local)?;
    wallet.shutdown().await;
    Ok(())
}

pub struct Deadlines3 {
    pub accept_secs: u64,
    pub pay_secs: u64,
    pub confirm_secs: u64,
}

pub async fn propose(g: &Global, dl: Deadlines3, fiat: &str, currency: &str) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let mut local = me.local();
    let saved = local
        .quote
        .clone()
        .context("no quote yet: run `pontfed customer quote` first")?;
    let (quote_bytes, quote) =
        verify_quote(&saved.descriptor.pubkey, &saved.quote_b64, &saved.signature)?;
    let d = descriptor::parse(&saved.descriptor)?;
    let current = me.relay.current(KIND_DESCRIPTOR, d.publisher, &d.d).await?;
    if current.map(|e| e.id) != Some(d.id) {
        bail!("the descriptor was replaced since the quote: ask for a new quote");
    }

    let t0 = now();
    if quote.valid_until <= t0 + dl.accept_secs {
        bail!("the quote expires before the agent can accept: use a shorter --accept-secs");
    }
    let wallet = me.wallet(&quote.invite_code).await?;
    let amount_sats = quote.amount_msat / 1000;
    let agent_pk = keys::parse_pubkey(&saved.agent)?;

    // the exact bytes the root commits to; no root id inside, see private.rs
    let terms = PrivateTerms {
        version: 1,
        profile: PROFILE.into(),
        commitment_scheme: pontmore_core::commitment::ALGORITHM.into(),
        customer: me.keys.public_key().to_hex(),
        agent: agent_pk.to_hex(),
        fedimint_recipient_key: wallet.escrow_pubkey()?,
        nonce: nostr::Keys::generate().public_key().to_hex()[..32].to_string(),
    };
    let terms_bytes = serde_json::to_vec(&terms)?;
    let mut commitments = BTreeMap::new();
    commitments.insert(PRIVATE_TERMS.to_string(), Commitment::over(&terms_bytes));
    commitments.insert(QUOTE.to_string(), Commitment::over(&quote_bytes));

    let content = Content {
        version: 2,
        profile: PROFILE.into(),
        terms: Terms {
            direction: Direction::FiatToBtc,
            fiat: Fiat {
                currency: currency.into(),
                amount: fiat.into(),
            },
            bitcoin: Bitcoin {
                amount: amount_sats.to_string(),
                unit: "sat".into(),
                network: "fedimint".into(),
            },
            payment_channel: "simulated-fiat@1".into(),
            deadlines: Deadlines {
                fiat_pay_by: t0 + dl.pay_secs,
                fiat_confirm_by: t0 + dl.confirm_secs,
            },
        },
        expires_at: t0 + dl.accept_secs,
        commitments,
    };
    let participants = Participants {
        agent: agent_pk,
        customer: me.keys.public_key(),
        escrow: keys::parse_pubkey(&saved.info.escrow_pubkey)?,
        resolver: keys::parse_pubkey(&saved.info.resolver_pubkey)?,
    };
    let event = root::build(&me.keys, &participants, &content, &d, t0)?;
    me.relay.publish(&event).await?;
    let root_id = event.id;

    let message = Message::Terms {
        terms_b64: B64.encode(&terms_bytes),
        quote_b64: saved.quote_b64.clone(),
        quote_signature: saved.signature.clone(),
    };
    let envelope = Envelope::new(root_id, message);
    private::send(&me.relay, &me.keys, &agent_pk, &envelope).await?;
    // the operator needs the customer's Fedimint key too, to check the contract
    private::send(&me.relay, &me.keys, &participants.escrow, &envelope).await?;

    local.coords.insert(
        root_id.to_hex(),
        CoordLocal {
            terms_b64: B64.encode(&terms_bytes),
            quote_b64: saved.quote_b64,
            quote_signature: saved.signature,
            recipient_key: terms.fedimint_recipient_key,
            invite: quote.invite_code,
            operator_url: saved.operator_url,
            escrow_id: None,
        },
    );
    me.save(&local)?;
    println!("proposed {fiat} {currency} for {amount_sats} sat (SIMULATED fiat)");
    println!(
        "deadlines: accept {}s, fiat_pay_by {}s, fiat_confirm_by {}s",
        dl.accept_secs, dl.pay_secs, dl.confirm_secs
    );
    println!("private terms sent to the agent and the operator (gift wrap)");
    println!("coordination {}", root_id.to_hex());
    wallet.shutdown().await;
    Ok(())
}

/// Checks the contract the agent made against everything the customer agreed
/// to, then posts `swap/fiat_sent`. Never pays on the operator's word alone.
pub async fn pay(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let root_id = parse_root(root_hex)?;
    let mut local = me.local();
    let c = local
        .coords
        .get(&root_id.to_hex())
        .context("this coordination is not in the customer's state")?
        .clone();
    let report = me.wait_phase(root_id, Phase::Secured, 60).await?;
    let root = &report.root;

    // the escrow id: sent privately by the agent, and named by core/secure
    let from_agent = private::receive(&me.relay, &me.keys, root_id).await?;
    let escrow_id = from_agent
        .into_iter()
        .find_map(|(sender, env)| match env.message {
            Message::Escrow { escrow_id } if sender == root.participants.agent => Some(escrow_id),
            _ => None,
        })
        .context("the agent has not sent the escrow id yet")?;
    let (fed, secured) =
        secured_escrow(&report).context("core/secure carries no fedimint reference")?;
    if secured != escrow_id {
        bail!("core/secure names a different escrow than the agent sent");
    }

    let wallet = me.wallet(&c.invite).await?;
    let (_, quote) = verify_quote(&root.participants.escrow, &c.quote_b64, &c.quote_signature)?;
    let confirm_by = root.content.terms.deadlines.fiat_confirm_by;
    let expected = Expected {
        federation_id: wallet.federation_id(),
        recipient_key: wallet.escrow_pubkey()?,
        arbiter_key: quote.arbiter_key.clone(),
        arbiter_fee_msat: quote.arbiter_fee_msat,
        fee_keys: quote.fee_keys.clone(),
        amount_msat: root.amount_sats()? * 1000,
        timeout_min: confirm_by,
        timeout_max: confirm_by + TIMEOUT_MAX_AFTER_CONFIRM_SECS,
        resolution_min: RESOLUTION_MIN_SECS,
        resolution_max: RESOLUTION_MAX_SECS,
    };
    if fed != expected.federation_id {
        bail!("core/secure names another federation");
    }
    let contract = wallet
        .contract(&escrow_id)
        .await?
        .context("the federation has no such contract")?;
    let bad = mismatches(&contract, &expected);
    if !bad.is_empty() {
        bail!(
            "NOT paying: the contract does not match the agreement:\n  - {}",
            bad.join("\n  - ")
        );
    }
    println!(
        "contract checked against the agreement: Active, {} locked, recipient is my key",
        sats(contract.amount_msat)
    );
    println!(
        "  arbiter key and fee match the quote, fallback Refund, timeout {}",
        rel(contract.timeout, root.created_at)
    );

    let pay_by = root.content.terms.deadlines.fiat_pay_by;
    if now() >= pay_by {
        bail!("fiat_pay_by has passed; swap/fiat_sent would be invalid");
    }
    // simulated: nothing is actually sent anywhere
    let reference = format!(
        "sim-{}",
        &nostr::Keys::generate().public_key().to_hex()[..12]
    );
    println!("[SIMULATED] fiat sent to the agent, opaque payment reference {reference}");
    me.post(
        root_id,
        report.tip,
        Action::FiatSent {
            payment_reference: reference,
        },
        &[],
    )
    .await?;

    local
        .coords
        .get_mut(&root_id.to_hex())
        .context("state")?
        .escrow_id = Some(escrow_id);
    me.save(&local)?;
    wallet.shutdown().await;
    Ok(())
}

/// Takes the agent's release signature and redeems the ecash.
pub async fn redeem(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let (_, report) = me.report(root_id).await?;
    let escrow_id = c
        .escrow_id
        .clone()
        .or_else(|| secured_escrow(&report).map(|(_, e)| e))
        .context("no escrow id known")?;

    let mut release = None;
    for _ in 0..60 {
        let msgs = private::receive(&me.relay, &me.keys, root_id).await?;
        release = msgs
            .into_iter()
            .find_map(|(sender, env)| match env.message {
                Message::Release {
                    escrow_id: e,
                    signature,
                } if sender == report.root.participants.agent && e == escrow_id => Some(signature),
                _ => None,
            });
        if release.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let signature = release.context("the agent has not sent a release signature")?;
    println!(
        "release signature received privately; submitting it now (it is a bearer authorisation)"
    );
    let wallet = me.wallet(&c.invite).await?;
    let before = wallet.balance_msat().await?;
    let got = wallet.release(&escrow_id, &signature).await?;
    println!(
        "redeemed: wallet {} -> {} (+{}; mint fees took the rest of the amount)",
        sats(before),
        sats(wallet.balance_msat().await?),
        sats(got)
    );
    wallet.shutdown().await;
    Ok(())
}

/// The agent never confirmed: open a dispute and bring in the arbiter.
pub async fn dispute(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let (_, report) = me.report(root_id).await?;
    let confirm_by = report.root.content.terms.deadlines.fiat_confirm_by;
    wait_wall("fiat_confirm_by", confirm_by).await;
    let (_, report) = me.report(root_id).await?;
    if report.state.phase != Phase::FiatSent || report.state.disputed {
        bail!("nothing to dispute: the chain is {}", report.state.label());
    }
    println!("the agent did not confirm by fiat_confirm_by: opening a dispute");
    me.post(
        root_id,
        report.tip,
        Action::OpenDispute {
            class: Some("fiat_not_received".into()),
        },
        &[],
    )
    .await?;
    let (_, escrow_id) = secured_escrow(&report).context("no escrow reference")?;
    let wallet = me.wallet(&c.invite).await?;
    let contract = wallet
        .contract(&escrow_id)
        .await?
        .context("contract missing")?;
    wait_federation("the contract timeout", &wallet, contract.timeout).await?;
    wallet.engage_arbiter(&escrow_id).await?;
    println!("arbiter engaged on the federation; the operator now rules");
    wallet.shutdown().await;
    Ok(())
}

pub async fn claim_cmd(g: &Global, root_hex: &str, wait_secs: u64) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let (_, report) = me.report(root_id).await?;
    let (_, escrow_id) = secured_escrow(&report).context("no escrow reference")?;
    let wallet = me.wallet(&c.invite).await?;
    claim(&wallet, &escrow_id, wait_secs).await?;
    wallet.shutdown().await;
    Ok(())
}

pub async fn fallback(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "customer").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let (_, report) = me.report(root_id).await?;
    let (_, escrow_id) = secured_escrow(&report).context("no escrow reference")?;
    let wallet = me.wallet(&c.invite).await?;
    let contract = wallet
        .contract(&escrow_id)
        .await?
        .context("contract missing")?;
    let resolve_by = contract
        .resolve_by
        .context("the contract is not disputed")?;
    wait_federation("resolve_by", &wallet, resolve_by + 60).await?;
    wallet.trigger_fallback(&escrow_id).await?;
    println!("silent arbiter: the Refund fallback was applied (no arbiter fee)");
    claim(&wallet, &escrow_id, 60).await?;
    wallet.shutdown().await;
    Ok(())
}
