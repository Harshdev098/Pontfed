//! The immutable coordination root (kind 7300) with `pontmore/swap@1` terms.

use std::collections::BTreeMap;

use nostr::{Event, EventId, Keys, PublicKey};
use serde::{Deserialize, Serialize};

use crate::commitment::Commitment;
use crate::descriptor::Descriptor;
use crate::{ESCROW_TYPE, KIND_ROOT, PROFILE, Result, agent, ensure, event, invalid};

pub const PRIVATE_TERMS: &str = "private_terms";
pub const QUOTE: &str = "quote";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Agent,
    Customer,
    Escrow,
    Resolver,
}

impl Role {
    const ALL: [Role; 4] = [Role::Agent, Role::Customer, Role::Escrow, Role::Resolver];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Agent => "swap/agent",
            Role::Customer => "swap/customer",
            Role::Escrow => "core/escrow",
            Role::Resolver => "core/resolver",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    FiatToBtc,
    BtcToFiat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fiat {
    pub currency: String,
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bitcoin {
    pub amount: String,
    pub unit: String,
    pub network: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deadlines {
    pub fiat_pay_by: u64,
    pub fiat_confirm_by: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    pub direction: Direction,
    pub fiat: Fiat,
    pub bitcoin: Bitcoin,
    pub payment_channel: String,
    pub deadlines: Deadlines,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub version: u32,
    pub profile: String,
    pub terms: Terms,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub commitments: BTreeMap<String, Commitment>,
}

#[derive(Debug, Clone, Copy)]
pub struct Participants {
    pub agent: PublicKey,
    pub customer: PublicKey,
    pub escrow: PublicKey,
    pub resolver: PublicKey,
}

impl Participants {
    pub fn key(&self, role: Role) -> PublicKey {
        match role {
            Role::Agent => self.agent,
            Role::Customer => self.customer,
            Role::Escrow => self.escrow,
            Role::Resolver => self.resolver,
        }
    }

    pub fn role_of(&self, pubkey: &PublicKey) -> Option<Role> {
        Role::ALL.into_iter().find(|r| self.key(*r) == *pubkey)
    }
}

#[derive(Debug, Clone)]
pub struct Root {
    /// The root event id is the coordination id.
    pub id: EventId,
    pub proposer: PublicKey,
    pub created_at: u64,
    pub participants: Participants,
    pub content: Content,
    pub descriptor_id: EventId,
    pub descriptor_coordinate: String,
}

impl Root {
    /// The application participant who did not propose.
    pub fn acceptor(&self) -> PublicKey {
        if self.proposer == self.participants.agent {
            self.participants.customer
        } else {
            self.participants.agent
        }
    }

    pub fn fiat_sender(&self) -> PublicKey {
        match self.content.terms.direction {
            Direction::FiatToBtc => self.participants.customer,
            Direction::BtcToFiat => self.participants.agent,
        }
    }

    /// Also the bitcoin provider: in both directions one party takes fiat and
    /// gives bitcoin.
    pub fn fiat_receiver(&self) -> PublicKey {
        match self.content.terms.direction {
            Direction::FiatToBtc => self.participants.agent,
            Direction::BtcToFiat => self.participants.customer,
        }
    }

    pub fn amount_sats(&self) -> Result<u64> {
        positive_integer(&self.content.terms.bitcoin.amount)
    }
}

pub fn build(
    keys: &Keys,
    participants: &Participants,
    content: &Content,
    descriptor: &Descriptor,
    created_at: u64,
) -> Result<Event> {
    let mut tags: Vec<Vec<String>> = Role::ALL
        .into_iter()
        .map(|r| event::strings(&["p", &participants.key(r).to_hex(), "", r.as_str()]))
        .collect();
    tags.push(event::strings(&[
        "e",
        &descriptor.id.to_hex(),
        "",
        "escrow-version",
    ]));
    tags.push(event::strings(&[
        "a",
        &descriptor.coordinate(),
        "",
        "escrow",
    ]));
    let json = serde_json::to_string(content).map_err(invalid)?;
    event::sign(keys, KIND_ROOT, json, tags, created_at)
}

pub fn parse(ev: &Event) -> Result<Root> {
    event::verify(ev, KIND_ROOT)?;
    let content: Content =
        serde_json::from_str(&ev.content).map_err(|e| invalid(format!("root content: {e}")))?;
    let participants = parse_participants(ev)?;
    ensure!(
        ev.pubkey == participants.agent || ev.pubkey == participants.customer,
        "the root signer must be the agent or the customer"
    );
    check_content(&content)?;

    let e: Vec<_> = event::tags(ev, "e").collect();
    ensure!(
        e.len() == 1 && e[0].get(3).is_some_and(|m| m == "escrow-version"),
        "root needs exactly one e tag, marked escrow-version"
    );
    let a: Vec<_> = event::tags(ev, "a").collect();
    ensure!(
        a.len() == 1 && a[0].get(3).is_some_and(|m| m == "escrow"),
        "root needs exactly one a tag, marked escrow"
    );
    agent::parse_coordinate(&a[0][1])?;

    Ok(Root {
        id: ev.id,
        proposer: ev.pubkey,
        created_at: ev.created_at.as_secs(),
        participants,
        content,
        descriptor_id: EventId::from_hex(&e[0][1]).map_err(invalid)?,
        descriptor_coordinate: a[0][1].clone(),
    })
}

fn parse_participants(ev: &Event) -> Result<Participants> {
    let mut keys = BTreeMap::new();
    for tag in event::tags(ev, "p") {
        let (Some(pubkey), Some(role)) = (tag.get(1), tag.get(3)) else {
            return Err(invalid("every root p tag needs a pubkey and a role"));
        };
        let role = Role::ALL
            .into_iter()
            .find(|r| r.as_str() == role)
            .ok_or_else(|| invalid(format!("unknown role {role}")))?;
        let pubkey = PublicKey::from_hex(pubkey).map_err(invalid)?;
        ensure!(
            keys.insert(role, pubkey).is_none(),
            "role {} is bound twice",
            role.as_str()
        );
    }
    let get = |r: Role| {
        keys.get(&r)
            .copied()
            .ok_or_else(|| invalid(format!("role {} is not bound", r.as_str())))
    };
    let p = Participants {
        agent: get(Role::Agent)?,
        customer: get(Role::Customer)?,
        escrow: get(Role::Escrow)?,
        resolver: get(Role::Resolver)?,
    };
    // swap@1 never says one key may hold two roles, so it may not.
    let distinct: std::collections::BTreeSet<_> = Role::ALL.iter().map(|r| p.key(*r)).collect();
    ensure!(distinct.len() == 4, "each role needs its own pubkey");
    Ok(p)
}

fn check_content(c: &Content) -> Result<()> {
    ensure!(c.version == 2, "unsupported PIP-02 version {}", c.version);
    ensure!(c.profile == PROFILE, "unsupported profile {}", c.profile);
    let t = &c.terms;
    ensure!(
        t.fiat.currency.len() == 3 && t.fiat.currency.bytes().all(|b| b.is_ascii_uppercase()),
        "fiat currency must be an ISO 4217 code"
    );
    ensure!(is_positive_decimal(&t.fiat.amount), "bad fiat amount");
    positive_integer(&t.bitcoin.amount)?;
    ensure!(t.bitcoin.unit == "sat", "bitcoin unit must be sat");
    ensure!(
        t.payment_channel
            .rsplit_once('@')
            .is_some_and(|(name, v)| !name.is_empty() && v.parse::<u32>().is_ok()),
        "payment_channel must be versioned, like name@1"
    );
    ensure!(
        c.expires_at < t.deadlines.fiat_pay_by
            && t.deadlines.fiat_pay_by < t.deadlines.fiat_confirm_by,
        "need expires_at < fiat_pay_by < fiat_confirm_by"
    );
    for (key, commitment) in &c.commitments {
        ensure!(
            key == PRIVATE_TERMS || key == QUOTE,
            "swap@1 does not define commitment {key}"
        );
        commitment.check_format()?;
    }
    Ok(())
}

fn positive_integer(s: &str) -> Result<u64> {
    ensure!(
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
        "amount must be a base-10 integer string"
    );
    let n: u64 = s.parse().map_err(invalid)?;
    ensure!(n > 0, "amount must be positive");
    Ok(n)
}

fn is_positive_decimal(s: &str) -> bool {
    let (int, frac) = s.split_once('.').unwrap_or((s, "0"));
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    digits(int) && digits(frac) && s.bytes().any(|b| matches!(b, b'1'..=b'9'))
}

/// Checks that `descriptor` is the revision the root pins and that it was
/// selectable when the root was made.
pub fn check_descriptor(root: &Root, descriptor: &Descriptor) -> Result<()> {
    ensure!(
        descriptor.id == root.descriptor_id,
        "not the descriptor revision the root pins"
    );
    ensure!(
        descriptor.coordinate() == root.descriptor_coordinate,
        "the root's e and a tags name different descriptors"
    );
    ensure!(
        descriptor.created_at <= root.created_at,
        "descriptor is newer than the root"
    );
    descriptor.ensure_selectable(
        root.created_at,
        ESCROW_TYPE,
        &root.content.terms.bitcoin.network,
    )
}
