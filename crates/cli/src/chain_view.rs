//! The showpiece: every event with its validation result, the state derived
//! from replaying them, and the Fedimint contract beside it.

use escrow_adapter::{ContractView, Status};
use nostr::PublicKey;
use pontmore_core::chain::{Bundle, Phase, Report, Verdict};
use pontmore_core::root::Role;

use crate::util::{rel, sats};

fn who(report: &Report, pk: &PublicKey) -> String {
    match report.root.participants.role_of(pk) {
        Some(Role::Agent) => "agent".into(),
        Some(Role::Customer) => "customer".into(),
        Some(Role::Escrow) => "operator/escrow".into(),
        Some(Role::Resolver) => "operator/resolver".into(),
        None => format!("stranger {}", &pk.to_hex()[..6]),
    }
}

/// `escrow` is `None` when no contract is known yet (before `core/secure`).
pub fn print(bundle: &Bundle, report: &Report, escrow: Option<&ContractView>, escrow_note: &str) {
    let root = &report.root;
    let t = &root.content.terms;
    let start = root.created_at;
    println!("EXPERIMENTAL pontfed chain viewer (test federation, simulated fiat)");
    println!("coordination  {}", root.id.to_hex());
    println!(
        "profile       {}   direction {:?}",
        root.content.profile, t.direction
    );
    println!(
        "terms         {} sat for {} {} (simulated)   descriptor {}",
        t.bitcoin.amount,
        t.fiat.amount,
        t.fiat.currency,
        &root.descriptor_id.to_hex()[..8]
    );
    println!(
        "deadlines     accept {}   fiat_pay_by {}   fiat_confirm_by {}",
        rel(root.content.expires_at, start),
        rel(t.deadlines.fiat_pay_by, start),
        rel(t.deadlines.fiat_confirm_by, start)
    );
    println!();
    println!(
        "{:<4} {:<7} {:<18} {:<27} {:<8} result",
        "#", "time", "signer", "action", "event"
    );
    println!(
        "{:<4} {:<7} {:<18} {:<27} {:<8} valid root, proposed",
        0,
        "+0s",
        who(report, &root.proposer),
        "root (proposal)",
        &root.id.to_hex()[..8]
    );
    let mut n = 0;
    for step in &report.steps {
        let result = match &step.verdict {
            Verdict::Accepted(state) => {
                n += 1;
                format!("ok -> {state}")
            }
            Verdict::Rejected(why) => format!("REJECTED: {why}"),
            Verdict::Fork => "FORK: valid, but a sibling shares its prev; frozen".into(),
        };
        let index = if matches!(step.verdict, Verdict::Accepted(_)) {
            n.to_string()
        } else {
            "-".into()
        };
        println!(
            "{:<4} {:<7} {:<18} {:<27} {:<8} {}",
            index,
            rel(step.created_at, start),
            who(report, &step.signer),
            step.action,
            &step.id.to_hex()[..8],
            result
        );
    }
    let _ = bundle;
    println!();
    let chain_state = report.state.label();
    let federation = match escrow {
        Some(c) => format!("{:?}", c.status).to_lowercase(),
        None => escrow_note.to_string(),
    };
    println!(
        "{:<20}{:<34}Fedimint contract (money)",
        "", "Pontmore chain (public mirror)"
    );
    println!(
        "{:<20}{:<34}{}",
        "state",
        if report.forked {
            format!("{chain_state}, FORKED")
        } else {
            chain_state
        },
        federation
    );
    if let Some(c) = escrow {
        println!(
            "{:<20}{:<34}amount {}, timeout +{}s, arbiter fee {}",
            "",
            "",
            sats(c.amount_msat),
            c.timeout as i64 - start as i64,
            sats(c.arbiter_fee_msat)
        );
    }
    println!("{:<20}{}", "consistency", consistency(report, escrow));
}

fn consistency(report: &Report, escrow: Option<&ContractView>) -> &'static str {
    let phase = report.state.phase;
    let Some(c) = escrow else {
        return if matches!(
            phase,
            Phase::Proposed | Phase::Accepted | Phase::Declined | Phase::Cancelled | Phase::Expired
        ) {
            "no contract is expected at this stage"
        } else {
            "the chain says secured but no contract was read"
        };
    };
    match (c.status, phase) {
        (Status::Released, Phase::Settled) | (Status::Refunded, Phase::Refunded) => {
            "in sync, final"
        }
        (Status::Released | Status::Refunded | Status::Split, p)
            if !matches!(p, Phase::Settled | Phase::Refunded) =>
        {
            "federation is final, the chain is behind: the operator mirrors it next"
        }
        (Status::Active, Phase::Settled | Phase::Refunded)
        | (Status::Disputed, Phase::Settled | Phase::Refunded) => {
            "MISMATCH: the chain claims a final outcome the federation has not reached"
        }
        (Status::Released, Phase::Refunded) | (Status::Refunded, Phase::Settled) => {
            "MISMATCH: opposite outcomes"
        }
        _ => "in sync, money still locked",
    }
}
