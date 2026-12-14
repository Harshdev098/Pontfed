//! Replays a coordination: PIP-02 linkage and kernel invariants plus the
//! `pontmore/swap@1` gates. Order comes only from `prev` links, never from the
//! order events arrive in or their timestamps. (Timestamps are only compared
//! with the deadlines in the root, as the profile requires.)

use std::collections::{BTreeMap, BTreeSet};

use nostr::{Event, EventId, PublicKey};
use serde::{Deserialize, Serialize};

use crate::action::{self, Action, Effect, Evidence, Parsed};
use crate::descriptor::{self, Descriptor};
use crate::root::{self, Role, Root};
use crate::{Invalid, Result, ensure, invalid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Proposed,
    Accepted,
    Secured,
    FiatSent,
    FiatConfirmed,
    SettlementAuthorized,
    RefundAuthorized,
    Declined,
    Cancelled,
    Expired,
    Settled,
    Refunded,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Proposed => "proposed",
            Phase::Accepted => "accepted",
            Phase::Secured => "secured",
            Phase::FiatSent => "fiat_sent",
            Phase::FiatConfirmed => "fiat_confirmed",
            Phase::SettlementAuthorized => "settlement_authorized",
            Phase::RefundAuthorized => "refund_authorized",
            Phase::Declined => "declined",
            Phase::Cancelled => "cancelled",
            Phase::Expired => "expired",
            Phase::Settled => "settled",
            Phase::Refunded => "refunded",
        }
    }
}

#[derive(Debug, Clone)]
pub struct State {
    pub phase: Phase,
    /// A dispute lies over the phase and freezes it.
    pub disputed: bool,
    secured: bool,
    /// Names of the once-only actions already applied, to name replays.
    applied: BTreeSet<&'static str>,
    pub payment_reference: Option<String>,
    pub secure_evidence: Vec<Evidence>,
}

impl State {
    fn new() -> Self {
        Self {
            phase: Phase::Proposed,
            disputed: false,
            secured: false,
            applied: BTreeSet::new(),
            payment_reference: None,
            secure_evidence: vec![],
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self.phase,
            Phase::Declined | Phase::Cancelled | Phase::Expired | Phase::Settled | Phase::Refunded
        )
    }

    pub fn label(&self) -> String {
        if self.disputed {
            format!("disputed (over {})", self.phase.as_str())
        } else {
            self.phase.as_str().into()
        }
    }
}

/// What the replay needs that is not in the events.
#[derive(Debug, Clone)]
pub struct Rules {
    /// Dispute effects the escrow service supports.
    pub supported_effects: Vec<Effect>,
    /// Committed bytes the caller holds, by commitment key.
    pub committed: BTreeMap<String, Vec<u8>>,
}

impl Default for Rules {
    /// What `openapi/fedimint-escrow-v1.0.0.yaml` declares.
    fn default() -> Self {
        Self {
            supported_effects: vec![Effect::AuthorizeSettlement, Effect::AuthorizeRefund],
            committed: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Holds the state after this action.
    Accepted(String),
    Rejected(String),
    Fork,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub id: EventId,
    pub signer: PublicKey,
    pub actor: Option<Role>,
    pub action: String,
    pub created_at: u64,
    pub verdict: Verdict,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub root: Root,
    /// Accepted actions in chain order, then everything that was not applied.
    pub steps: Vec<Step>,
    pub state: State,
    pub forked: bool,
    /// The event the next action has to name as `prev`.
    pub tip: EventId,
}

impl Report {
    pub fn rejections(&self) -> impl Iterator<Item = &str> {
        self.steps.iter().filter_map(|s| match &s.verdict {
            Verdict::Rejected(why) => Some(why.as_str()),
            _ => None,
        })
    }
}

/// Fails only if the root itself cannot be trusted. Bad actions are reported
/// per step and leave the state untouched.
pub fn validate(
    root_event: &Event,
    descriptor_event: &Event,
    actions: &[Event],
    rules: &Rules,
) -> Result<Report> {
    let root = root::parse(root_event)?;
    let descriptor = descriptor::parse(descriptor_event)?;
    root::check_descriptor(&root, &descriptor)?;
    for (key, bytes) in &rules.committed {
        if let Some(commitment) = root.content.commitments.get(key) {
            commitment
                .verify(bytes)
                .map_err(|e| invalid(format!("{key}: {e}")))?;
        }
    }

    let mut steps = Vec::new();
    let mut pending: Vec<(&Event, Parsed)> = Vec::new();
    let mut seen = BTreeSet::new();
    for ev in actions {
        if !seen.insert(ev.id) {
            steps.push(step(
                &root,
                ev,
                "?",
                Verdict::Rejected("duplicate event id".into()),
            ));
            continue;
        }
        match action::parse(ev) {
            Ok(p) if p.root == root.id => pending.push((ev, p)),
            Ok(p) => steps.push(step(
                &root,
                ev,
                p.action.name(),
                Verdict::Rejected("references another root".into()),
            )),
            Err(e) => steps.push(step(&root, ev, "?", Verdict::Rejected(e.0))),
        }
    }
    // Output order for unrelated events must not depend on the relay.
    pending.sort_by_key(|(ev, _)| ev.id);

    let mut state = State::new();
    let mut tip = root.id;
    let mut forked = false;
    let mut chain = Vec::new();
    loop {
        let (candidates, rest): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|(_, p)| p.prev == tip);
        pending = rest;
        if candidates.is_empty() {
            break;
        }
        let mut valid = Vec::new();
        for (ev, parsed) in candidates {
            match apply(&root, &descriptor, rules, &state, ev, &parsed) {
                Ok(next) => valid.push((ev, parsed, next)),
                Err(Invalid(why)) => steps.push(step(
                    &root,
                    ev,
                    parsed.action.name(),
                    Verdict::Rejected(why),
                )),
            }
        }
        match valid.len() {
            0 => break,
            1 => {
                let (ev, parsed, next) = valid.remove(0);
                chain.push(step(
                    &root,
                    ev,
                    parsed.action.name(),
                    Verdict::Accepted(next.label()),
                ));
                state = next;
                tip = ev.id;
            }
            _ => {
                forked = true;
                for (ev, parsed, _) in valid {
                    chain.push(step(&root, ev, parsed.action.name(), Verdict::Fork));
                }
                break;
            }
        }
    }
    for (ev, parsed) in pending {
        let why = if forked {
            "follows a fork; the chain is frozen"
        } else {
            "wrong prev: does not extend the chain tip"
        };
        steps.push(step(
            &root,
            ev,
            parsed.action.name(),
            Verdict::Rejected(why.into()),
        ));
    }
    chain.extend(steps);
    Ok(Report {
        root,
        steps: chain,
        state,
        forked,
        tip,
    })
}

fn step(root: &Root, ev: &Event, action: &str, verdict: Verdict) -> Step {
    Step {
        id: ev.id,
        signer: ev.pubkey,
        actor: root.participants.role_of(&ev.pubkey),
        action: action.into(),
        created_at: ev.created_at.as_secs(),
        verdict,
    }
}

/// One transition: authority, then preconditions, then the new state.
fn apply(
    root: &Root,
    descriptor: &Descriptor,
    rules: &Rules,
    state: &State,
    ev: &Event,
    parsed: &Parsed,
) -> Result<State> {
    let by = ev.pubkey;
    let at = ev.created_at.as_secs();
    let action = &parsed.action;
    ensure!(
        !state.is_terminal(),
        "action after terminal state {}",
        state.phase.as_str()
    );

    let p = &root.participants;
    let party = by == p.agent || by == p.customer;
    let authorised = match action {
        Action::Accept | Action::Decline => by == root.acceptor(),
        Action::Secure | Action::Settle | Action::Refund => by == p.escrow,
        Action::ResolveDispute { .. } => by == p.resolver,
        Action::FiatSent { .. } => by == root.fiat_sender(),
        Action::FiatConfirmed { .. } | Action::AuthorizeSettlement => by == root.fiat_receiver(),
        // the bitcoin provider is the fiat receiver
        Action::AuthorizeRefund => by == root.fiat_receiver(),
        Action::Cancel if state.phase == Phase::Proposed => by == root.proposer,
        Action::Cancel | Action::Expire | Action::OpenDispute { .. } => party,
    };
    ensure!(authorised, "unauthorised signer for {}", action.name());

    if state.disputed {
        ensure!(
            matches!(action, Action::ResolveDispute { .. }),
            "frozen: the coordination is disputed"
        );
    }

    let deadlines = &root.content.terms.deadlines;
    let need = |phase: Phase| {
        ensure!(
            !state.applied.contains(action.name()),
            "replayed action: {} was already applied",
            action.name()
        );
        ensure!(
            state.phase == phase,
            "{} needs state {}, but it is {}",
            action.name(),
            phase.as_str(),
            state.phase.as_str()
        );
        Ok(())
    };
    let mut next = state.clone();
    match action {
        Action::Accept => {
            need(Phase::Proposed)?;
            ensure!(
                at < root.content.expires_at,
                "the proposal expired before this accept"
            );
            ensure!(
                at < descriptor.content.expires_at,
                "the escrow descriptor expired before this accept"
            );
            next.phase = Phase::Accepted;
        }
        Action::Decline => {
            need(Phase::Proposed)?;
            next.phase = Phase::Declined;
        }
        Action::Cancel => {
            ensure!(
                matches!(state.phase, Phase::Proposed | Phase::Accepted),
                "cannot cancel once secured"
            );
            next.phase = Phase::Cancelled;
        }
        Action::Expire => {
            need(Phase::Proposed)?;
            ensure!(
                at >= root.content.expires_at,
                "the proposal has not expired yet"
            );
            next.phase = Phase::Expired;
        }
        Action::Secure => {
            need(Phase::Accepted)?;
            next.secured = true;
            next.secure_evidence = parsed.evidence.clone();
            next.phase = Phase::Secured;
        }
        Action::FiatSent { payment_reference } => {
            need(Phase::Secured)?;
            ensure!(at < deadlines.fiat_pay_by, "after fiat_pay_by");
            next.payment_reference = Some(payment_reference.clone());
            next.phase = Phase::FiatSent;
        }
        Action::FiatConfirmed { payment_reference } => {
            need(Phase::FiatSent)?;
            ensure!(at < deadlines.fiat_confirm_by, "after fiat_confirm_by");
            ensure!(
                state.payment_reference.as_ref() == Some(payment_reference),
                "payment_reference does not match swap/fiat_sent"
            );
            next.phase = Phase::FiatConfirmed;
        }
        Action::AuthorizeSettlement => {
            need(Phase::FiatConfirmed)?;
            next.phase = Phase::SettlementAuthorized;
        }
        Action::Settle => {
            need(Phase::SettlementAuthorized)?;
            next.phase = Phase::Settled;
        }
        Action::AuthorizeRefund => {
            need(Phase::Secured)?;
            ensure!(
                at >= deadlines.fiat_pay_by,
                "fiat_pay_by has not passed yet"
            );
            next.phase = Phase::RefundAuthorized;
        }
        Action::Refund => {
            need(Phase::RefundAuthorized)?;
            next.phase = Phase::Refunded;
        }
        Action::OpenDispute { .. } => {
            ensure!(
                state.phase != Phase::Proposed,
                "nothing accepted to dispute yet"
            );
            next.disputed = true;
        }
        Action::ResolveDispute { effect, .. } => {
            ensure!(state.disputed, "there is no open dispute");
            resolve(&mut next, rules, *effect)?;
        }
    }
    if !matches!(
        action,
        Action::OpenDispute { .. } | Action::ResolveDispute { .. }
    ) {
        next.applied.insert(action.name());
    }
    Ok(next)
}

fn resolve(next: &mut State, rules: &Rules, effect: Effect) -> Result<()> {
    ensure!(
        rules.supported_effects.contains(&effect),
        "the escrow service does not support this effect"
    );
    next.disputed = false;
    match effect {
        Effect::Resume => {}
        // Stricter than the letter of PIP-02, see docs/findings.md.
        Effect::AuthorizeSettlement | Effect::AuthorizeRefund if !next.secured => {
            return Err(invalid("cannot authorise money that was never secured"));
        }
        Effect::AuthorizeSettlement => next.phase = Phase::SettlementAuthorized,
        Effect::AuthorizeRefund => next.phase = Phase::RefundAuthorized,
        Effect::Cancel => next.phase = Phase::Cancelled,
    }
    Ok(())
}

/// A saved chain: everything `validate` needs, as one JSON file. This is what
/// `pontfed chain --save` writes and `pontfed chain --file` replays.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bundle {
    pub descriptor: Event,
    pub root: Event,
    pub actions: Vec<Event>,
    /// Committed bytes by commitment key, as text (the demo commits JSON).
    #[serde(default)]
    pub committed: BTreeMap<String, String>,
}

impl Bundle {
    pub fn validate(&self) -> Result<Report> {
        let rules = Rules {
            committed: self
                .committed
                .iter()
                .map(|(k, v)| (k.clone(), v.clone().into_bytes()))
                .collect(),
            ..Rules::default()
        };
        validate(&self.root, &self.descriptor, &self.actions, &rules)
    }
}
