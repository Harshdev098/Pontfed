//! The agent: provides bitcoin (as Fedimint funder), receives simulated fiat.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use nostr_io::private::{self, Envelope, Message, PrivateTerms};
use operator::api::{RegisterRequest, RegisterResponse};
use operator::verify_quote;
use pontmore_core::action::Action;
use pontmore_core::chain::Phase;
use pontmore_core::root::{self, Direction, PRIVATE_TERMS, QUOTE};
use pontmore_core::{KIND_DESCRIPTOR, PROFILE, agent};

use crate::common::{claim, secured_escrow};
use crate::ctx::{Actor, Global, parse_root};
use crate::discovery::{discover_descriptor, http};
use crate::state::CoordLocal;
use crate::util::{now, rel, sats, wait_federation, wait_wall};

/// PIP-00: announce `pontmore/swap@1` and point at the operator's descriptor.
pub async fn publish(g: &Global) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let url = g
        .operator_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:7878".into());
    let info: operator::api::Info = http()?
        .get(format!("{url}/v1/info"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let (publisher, d) = agent::parse_coordinate(&info.descriptor_coordinate)?;
    let descriptor_event = me
        .relay
        .current(KIND_DESCRIPTOR, publisher, &d)
        .await?
        .context("the operator's descriptor is not on the relay")?;
    let found = discover_descriptor(g, descriptor_event).await?;
    let event = agent::build(&me.keys, PROFILE, &found.descriptor.coordinate(), now())?;
    me.relay.publish(&event).await?;
    println!(
        "agent {} announces {PROFILE}, escrow {}",
        me.keys.public_key().to_hex(),
        found.descriptor.coordinate()
    );
    Ok(())
}

/// Verifies everything the profile requires before `core/accept`.
pub async fn accept(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let (mut bundle, _) = me.report(root_id).await?;
    let root = root::parse(&bundle.root)?;
    if root.participants.agent != me.keys.public_key() {
        bail!("this coordination does not bind my key as swap/agent");
    }
    if root.content.terms.direction != Direction::FiatToBtc {
        bail!("this demo only does fiat_to_btc");
    }

    // the committed bytes, sent privately by the proposer
    let msgs = private::receive(&me.relay, &me.keys, root_id).await?;
    let (terms_b64, quote_b64, quote_sig) = msgs
        .into_iter()
        .find_map(|(sender, env)| match env.message {
            Message::Terms {
                terms_b64,
                quote_b64,
                quote_signature,
            } if sender == root.proposer => Some((terms_b64, quote_b64, quote_signature)),
            _ => None,
        })
        .context("the proposer's private terms have not arrived")?;
    let terms_bytes = B64.decode(&terms_b64)?;
    let (quote_bytes, quote) = verify_quote(&root.participants.escrow, &quote_b64, &quote_sig)?;
    bundle.committed.insert(
        PRIVATE_TERMS.into(),
        String::from_utf8(terms_bytes.clone())?,
    );
    bundle
        .committed
        .insert(QUOTE.into(), String::from_utf8(quote_bytes)?);
    let report = bundle
        .validate()
        .context("the root or its commitments are invalid")?;
    println!(
        "root valid; private terms and quote match their commitments (sha256 over the exact bytes)"
    );

    let terms: PrivateTerms = serde_json::from_slice(&terms_bytes)?;
    if terms.profile != PROFILE
        || terms.customer != root.participants.customer.to_hex()
        || terms.agent != root.participants.agent.to_hex()
    {
        bail!("the private terms name other participants");
    }
    if quote.amount_msat != root.amount_sats()? * 1000 || quote.valid_until <= now() {
        bail!("the quote does not match the root terms or has expired");
    }
    println!(
        "quote signature verifies, matches the root amount, valid for {}s more",
        quote.valid_until - now()
    );

    // the descriptor must still be current, and the operator must be who the root says
    let current = me
        .relay
        .current(
            KIND_DESCRIPTOR,
            bundle.descriptor.pubkey,
            &pontmore_core::descriptor::parse(&bundle.descriptor)?.d,
        )
        .await?;
    if current.map(|e| e.id) != Some(bundle.descriptor.id) {
        bail!("the pinned descriptor revision is no longer current");
    }
    let found = discover_descriptor(g, bundle.descriptor.clone()).await?;
    if found.info.escrow_pubkey != root.participants.escrow.to_hex()
        || found.info.resolver_pubkey != root.participants.resolver.to_hex()
    {
        bail!("the root binds escrow/resolver keys the service does not announce");
    }
    println!("descriptor current; operator keys in the root equal /v1/info; schema validated");

    if report.state.phase != Phase::Proposed || now() >= root.content.expires_at {
        bail!(
            "cannot accept: the swap is {} (root expires {})",
            report.state.label(),
            rel(root.content.expires_at, now())
        );
    }
    me.post(root_id, report.tip, Action::Accept, &[]).await?;

    let mut local = me.local();
    local.coords.insert(
        root_id.to_hex(),
        CoordLocal {
            terms_b64,
            quote_b64,
            quote_signature: quote_sig,
            recipient_key: terms.fedimint_recipient_key,
            invite: quote.invite_code,
            operator_url: found.operator_url,
            escrow_id: None,
        },
    );
    me.save(&local)
}

/// Locks the bitcoin: creates the contract, registers it, tells the customer.
pub async fn fund(g: &Global, root_hex: &str, margin_secs: u64) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let mut local = me.local();
    let c = local
        .coords
        .get(&root_id.to_hex())
        .context("not accepted by this agent yet")?
        .clone();
    let report = me.wait_phase(root_id, Phase::Accepted, 30).await?;
    let (_, quote) = verify_quote(
        &report.root.participants.escrow,
        &c.quote_b64,
        &c.quote_signature,
    )?;
    let confirm_by = report.root.content.terms.deadlines.fiat_confirm_by;

    let wallet = me.wallet(&c.invite).await?;
    let fees = wallet
        .fee_quote(quote.amount_msat, quote.fee_keys.len())
        .await?;
    let before = wallet.balance_msat().await?;
    println!(
        "locking {}: federation escrow fee {}, all fees on top {}",
        sats(quote.amount_msat),
        sats(fees.escrow_fee_msat),
        sats(fees.total_fee_msat)
    );
    if before < quote.amount_msat + fees.total_fee_msat {
        bail!(
            "the agent wallet holds {} but needs {}: run `pontfed faucet agent`",
            sats(before),
            sats(quote.amount_msat + fees.total_fee_msat)
        );
    }
    let created = wallet
        .create_escrow(escrow_adapter::NewEscrow {
            recipient_key: c.recipient_key.clone(),
            arbiter_key: quote.arbiter_key.clone(),
            arbiter_fee_msat: quote.arbiter_fee_msat,
            fee_keys: quote.fee_keys.clone(),
            amount_msat: quote.amount_msat,
            // a margin after fiat_confirm_by, so a late release can still be redeemed
            timeout_at: confirm_by + margin_secs,
            resolution_period_secs: 600,
        })
        .await?;
    println!(
        "escrow {} created; wallet {} -> {}",
        &created.escrow_id[..16],
        sats(before),
        sats(wallet.balance_msat().await?)
    );

    let response = http()?
        .post(format!("{}/v1/escrows", c.operator_url))
        .json(&RegisterRequest {
            coordination_id: root_id.to_hex(),
            escrow_id: created.escrow_id.clone(),
        })
        .send()
        .await?;
    if !response.status().is_success() {
        let body: operator::api::ErrorBody = response.json().await?;
        bail!(
            "the operator refused to secure it: {} {:?}",
            body.error,
            body.reasons
        );
    }
    let registered: RegisterResponse = response.json().await?;
    println!("operator: {}", registered.status);

    let envelope = Envelope::new(
        root_id,
        Message::Escrow {
            escrow_id: created.escrow_id.clone(),
        },
    );
    private::send(
        &me.relay,
        &me.keys,
        &report.root.participants.customer,
        &envelope,
    )
    .await?;
    local
        .coords
        .get_mut(&root_id.to_hex())
        .context("state")?
        .escrow_id = Some(created.escrow_id.clone());
    me.save(&local)?;

    let secured = me.wait_phase(root_id, Phase::Secured, 30).await?;
    match secured_escrow(&secured) {
        Some((_, e)) if e == created.escrow_id => println!("chain: core/secure names my escrow"),
        _ => bail!("core/secure names a different escrow"),
    }
    wallet.shutdown().await;
    Ok(())
}

/// Confirms the simulated fiat arrived and releases the ecash.
pub async fn confirm(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let escrow_id = c.escrow_id.clone().context("no escrow was created")?;
    let report = me.wait_phase(root_id, Phase::FiatSent, 60).await?;
    let reference = report
        .state
        .payment_reference
        .clone()
        .context("no payment reference")?;
    if now() >= report.root.content.terms.deadlines.fiat_confirm_by {
        bail!("fiat_confirm_by has passed; the customer may dispute");
    }
    println!("[SIMULATED] fiat receipt checked for payment reference {reference}");
    let confirmed = me
        .post(
            root_id,
            report.tip,
            Action::FiatConfirmed {
                payment_reference: reference,
            },
            &[],
        )
        .await?;
    me.post(root_id, confirmed.id, Action::AuthorizeSettlement, &[])
        .await?;

    // only after the public authorisation: the bearer signature goes out privately
    let wallet = me.wallet(&c.invite).await?;
    let signature = wallet.sign_release(&escrow_id).await?;
    let envelope = Envelope::new(
        root_id,
        Message::Release {
            escrow_id,
            signature,
        },
    );
    private::send(
        &me.relay,
        &me.keys,
        &report.root.participants.customer,
        &envelope,
    )
    .await?;
    println!("release signature sent privately to the customer (never in a public event)");
    wallet.shutdown().await;
    Ok(())
}

/// Nobody paid: authorise the refund as soon as fiat_pay_by has passed.
pub async fn authorize_refund(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let (_, report) = me.report(root_id).await?;
    wait_wall(
        "fiat_pay_by",
        report.root.content.terms.deadlines.fiat_pay_by,
    )
    .await;
    let (_, report) = me.report(root_id).await?;
    if report.state.phase != Phase::Secured || report.state.disputed {
        bail!(
            "no refund to authorise: the chain is {}",
            report.state.label()
        );
    }
    println!("fiat_pay_by passed with no swap/fiat_sent");
    me.post(root_id, report.tip, Action::AuthorizeRefund, &[])
        .await?;
    println!(
        "note: Fedimint has no unilateral refund before the contract timeout; next is `agent engage`"
    );
    Ok(())
}

/// After the contract timeout, bring in the arbiter.
pub async fn engage(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let escrow_id = c.escrow_id.context("no escrow")?;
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
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let wallet = me.wallet(&c.invite).await?;
    claim(&wallet, &c.escrow_id.context("no escrow")?, wait_secs).await?;
    wallet.shutdown().await;
    Ok(())
}

pub async fn fallback(g: &Global, root_hex: &str) -> Result<()> {
    let me = Actor::new(g, "agent").await?;
    let root_id = parse_root(root_hex)?;
    let c = me
        .local()
        .coords
        .get(&root_id.to_hex())
        .context("unknown coordination")?
        .clone();
    let escrow_id = c.escrow_id.context("no escrow")?;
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
    let _ = Duration::from_secs(0);
    Ok(())
}
