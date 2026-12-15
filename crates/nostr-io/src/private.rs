//! The private channel: NIP-59 gift wraps carrying small JSON envelopes.
//!
//! Keys, signatures and payment details travel only here, never in public
//! events. Every envelope names the profile, the coordination and the roles it
//! is meant for. The coordination id is NOT part of the committed private
//! terms (the root commits to those, so the id cannot be inside them); it
//! rides in the envelope around them.

use anyhow::{Context, Result};
use nostr::nips::nip59::UnwrappedGift;
use nostr::{Event, EventBuilder, EventId, Filter, Keys, Kind, PublicKey, Tag};
use serde::{Deserialize, Serialize};

use crate::relay::Relay;

/// Application kind of the rumor inside the gift wrap. Not a registered kind.
pub const RUMOR_KIND: u16 = 7310;

/// The exact bytes of this JSON are what `commitments.private_terms` commits to.
/// It cannot contain the coordination id, because the root (whose id that is)
/// holds this file's digest. The nonce keeps the digest from being guessable.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateTerms {
    pub version: u32,
    pub profile: String,
    pub commitment_scheme: String,
    pub customer: String,
    pub agent: String,
    /// 33-byte compressed Fedimint key that will receive the ecash.
    pub fedimint_recipient_key: String,
    pub nonce: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Customer to agent and operator: the committed bytes behind the root.
    Terms {
        terms_b64: String,
        quote_b64: String,
        quote_signature: String,
    },
    /// Agent to customer.
    Escrow { escrow_id: String },
    /// Agent to customer. A bearer authorisation until the contract leaves Active.
    Release {
        escrow_id: String,
        signature: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub profile: String,
    pub coordination_id: String,
    pub commitment_scheme: String,
    #[serde(flatten)]
    pub message: Message,
}

impl Envelope {
    pub fn new(coordination_id: EventId, message: Message) -> Self {
        Self {
            profile: pontmore_core::PROFILE.into(),
            coordination_id: coordination_id.to_hex(),
            commitment_scheme: pontmore_core::commitment::ALGORITHM.into(),
            message,
        }
    }
}

pub async fn send(relay: &Relay, from: &Keys, to: &PublicKey, envelope: &Envelope) -> Result<()> {
    let rumor = EventBuilder::new(Kind::Custom(RUMOR_KIND), serde_json::to_string(envelope)?)
        .tag(Tag::event(EventId::from_hex(&envelope.coordination_id)?))
        .build(from.public_key());
    let wrap = EventBuilder::gift_wrap(from, to, rumor, []).await?;
    relay.publish(&wrap).await
}

/// Every envelope for `coordination` addressed to `me`, with the verified
/// sender. NIP-59 unwrapping already checks that the seal and rumor authors
/// agree; callers must still check the sender is who they expect.
pub async fn receive(
    relay: &Relay,
    me: &Keys,
    coordination: EventId,
) -> Result<Vec<(PublicKey, Envelope)>> {
    let wraps: Vec<Event> = relay
        .fetch(Filter::new().kind(Kind::GiftWrap).pubkey(me.public_key()))
        .await?;
    let mut out = Vec::new();
    for wrap in wraps {
        let Ok(gift) = UnwrappedGift::from_gift_wrap(me, &wrap).await else {
            continue; // not for us, or not a valid wrap
        };
        if gift.rumor.kind != Kind::Custom(RUMOR_KIND) {
            continue;
        }
        let envelope: Envelope =
            serde_json::from_str(&gift.rumor.content).context("malformed private envelope")?;
        if envelope.coordination_id == coordination.to_hex()
            && envelope.profile == pontmore_core::PROFILE
        {
            out.push((gift.sender, envelope));
        }
    }
    Ok(out)
}
