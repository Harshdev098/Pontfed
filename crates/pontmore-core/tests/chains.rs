//! Fixture-based tests for the chain validator. Fixtures are signed with fixed
//! test keys and committed. Regenerate with:
//! `cargo test -p pontmore-core -- --ignored regenerate_fixtures`

use std::collections::BTreeMap;
use std::path::PathBuf;

use nostr::{Event, EventId, Keys, SecretKey};
use pontmore_core::action::{self, Action, Effect, Evidence};
use pontmore_core::chain::{Bundle, Phase, Verdict};
use pontmore_core::commitment::Commitment;
use pontmore_core::descriptor::{self, Content as DescriptorContent, Schema, Service};
use pontmore_core::root::{
    self, Bitcoin, Content, Deadlines, Direction, Fiat, Participants, Terms,
};
use serde::{Deserialize, Serialize};

const T0: u64 = 1_780_000_000;
const ROOT_EXPIRES: u64 = T0 + 180;
const PAY_BY: u64 = T0 + 300;
const CONFIRM_BY: u64 = T0 + 480;

fn keys(n: u8) -> Keys {
    Keys::new(SecretKey::from_slice(&[n; 32]).expect("valid secret"))
}

struct World {
    agent: Keys,
    customer: Keys,
    escrow: Keys,
    resolver: Keys,
}

fn world() -> World {
    World {
        agent: keys(1),
        customer: keys(2),
        escrow: keys(3),
        resolver: keys(4),
    }
}

fn descriptor_event(w: &World, expires_at: u64) -> Event {
    let content = DescriptorContent {
        version: 1,
        escrow_type: "fedimint_escrow".into(),
        networks: vec!["fedimint".into()],
        expires_at,
        service: Some(Service {
            schema: Schema {
                kind: "openapi".into(),
                url: "https://example.com/fedimint-escrow-v1.0.0.yaml".into(),
            },
        }),
    };
    descriptor::build(&w.escrow, "fedimint-escrow", &content, T0 - 600).expect("descriptor")
}

fn root_event(w: &World, descriptor: &Event, commitments: BTreeMap<String, Commitment>) -> Event {
    let content = Content {
        version: 2,
        profile: "pontmore/swap@1".into(),
        terms: Terms {
            direction: Direction::FiatToBtc,
            fiat: Fiat {
                currency: "KES".into(),
                amount: "1000".into(),
            },
            bitcoin: Bitcoin {
                amount: "60000".into(),
                unit: "sat".into(),
                network: "fedimint".into(),
            },
            payment_channel: "simulated@1".into(),
            deadlines: Deadlines {
                fiat_pay_by: PAY_BY,
                fiat_confirm_by: CONFIRM_BY,
            },
        },
        expires_at: ROOT_EXPIRES,
        commitments,
    };
    let participants = Participants {
        agent: w.agent.public_key(),
        customer: w.customer.public_key(),
        escrow: w.escrow.public_key(),
        resolver: w.resolver.public_key(),
    };
    let d = descriptor::parse(descriptor).expect("descriptor parses");
    root::build(&w.customer, &participants, &content, &d, T0).expect("root")
}

/// Builds a chain one signed action at a time.
struct Chain {
    root: Event,
    descriptor: Event,
    actions: Vec<Event>,
    tip: EventId,
    committed: BTreeMap<String, String>,
}

impl Chain {
    fn new(w: &World) -> Self {
        let descriptor = descriptor_event(w, T0 + 86_400);
        let root = root_event(w, &descriptor, BTreeMap::new());
        Self {
            tip: root.id,
            root,
            descriptor,
            actions: vec![],
            committed: BTreeMap::new(),
        }
    }

    /// Appends an action after the current tip.
    fn push(&mut self, who: &Keys, action: Action, at: u64) -> &mut Self {
        let prev = self.tip;
        self.push_after(prev, who, action, at)
    }

    /// Appends an action after `prev`, which moves the tip to the new event.
    fn push_after(&mut self, prev: EventId, who: &Keys, action: Action, at: u64) -> &mut Self {
        let ev = self.sign(prev, who, &action, at);
        self.tip = ev.id;
        self.actions.push(ev);
        self
    }

    /// A sibling that does not move the tip.
    fn side(&mut self, prev: EventId, who: &Keys, action: Action, at: u64) -> &mut Self {
        let ev = self.sign(prev, who, &action, at);
        self.actions.push(ev);
        self
    }

    fn sign(&self, prev: EventId, who: &Keys, action: &Action, at: u64) -> Event {
        let evidence: Vec<Evidence> = match action {
            Action::Secure => vec![Evidence::opaque("fedimint:fed:escrow")],
            _ => vec![],
        };
        action::build(who, self.root.id, prev, action, &evidence, at).expect("action")
    }

    fn bundle(&self) -> Bundle {
        Bundle {
            descriptor: self.descriptor.clone(),
            root: self.root.clone(),
            actions: self.actions.clone(),
            committed: self.committed.clone(),
        }
    }
}

fn paid() -> Action {
    Action::FiatSent {
        payment_reference: "pay-0001".into(),
    }
}

fn confirmed() -> Action {
    Action::FiatConfirmed {
        payment_reference: "pay-0001".into(),
    }
}

/// accept, secure
fn secured(w: &World) -> Chain {
    let mut c = Chain::new(w);
    c.push(&w.agent, Action::Accept, T0 + 20)
        .push(&w.escrow, Action::Secure, T0 + 40);
    c
}

fn happy(w: &World) -> Chain {
    let mut c = secured(w);
    c.push(&w.customer, paid(), T0 + 100)
        .push(&w.agent, confirmed(), T0 + 150)
        .push(&w.agent, Action::AuthorizeSettlement, T0 + 160)
        .push(&w.escrow, Action::Settle, T0 + 200);
    c
}

#[derive(Serialize, Deserialize)]
struct Expect {
    state: Option<String>,
    forked: bool,
    /// One substring per rejected step, in any order.
    rejected: Vec<String>,
    root_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Fixture {
    description: String,
    expect: Expect,
    #[serde(flatten)]
    bundle: Bundle,
}

fn fixtures() -> Vec<(&'static str, Fixture)> {
    let w = world();
    let mut out = Vec::new();
    let mut add = |name,
                   description: &str,
                   chain: Chain,
                   state: Option<&str>,
                   forked,
                   rejected: &[&str],
                   root_error: Option<&str>| {
        out.push((
            name,
            Fixture {
                description: description.into(),
                expect: Expect {
                    state: state.map(String::from),
                    forked,
                    rejected: rejected.iter().map(|s| s.to_string()).collect(),
                    root_error: root_error.map(String::from),
                },
                bundle: chain.bundle(),
            },
        ));
    };

    add(
        "valid_happy_chain",
        "scenario A: accept, secure, fiat_sent, fiat_confirmed, authorize_settlement, settle",
        happy(&w),
        Some("settled"),
        false,
        &[],
        None,
    );

    let mut c = secured(&w);
    c.push(&w.agent, Action::AuthorizeRefund, PAY_BY + 10).push(
        &w.escrow,
        Action::Refund,
        PAY_BY + 400,
    );
    add(
        "valid_refund_chain",
        "scenario B: nobody paid, refund after fiat_pay_by",
        c,
        Some("refunded"),
        false,
        &[],
        None,
    );

    let mut c = secured(&w);
    c.push(&w.customer, paid(), T0 + 100)
        .push(
            &w.customer,
            Action::OpenDispute {
                class: Some("fiat_not_received".into()),
            },
            CONFIRM_BY + 10,
        )
        .push(
            &w.resolver,
            Action::ResolveDispute {
                policy: "demo-placeholder@1".into(),
                effect: Effect::AuthorizeSettlement,
            },
            CONFIRM_BY + 60,
        )
        .push(&w.escrow, Action::Settle, CONFIRM_BY + 90);
    add(
        "valid_dispute_chain",
        "scenario C: customer paid, agent silent, dispute resolved to settlement",
        c,
        Some("settled"),
        false,
        &[],
        None,
    );

    let mut c = Chain::new(&w);
    c.push(&w.agent, Action::Accept, T0 + 20)
        .push(&w.agent, Action::Secure, T0 + 40);
    add(
        "unauthorised_signer",
        "core/secure signed by the agent, not the bound escrow key",
        c,
        Some("accepted"),
        false,
        &["unauthorised signer"],
        None,
    );

    let mut c = Chain::new(&w);
    c.push(&w.agent, Action::Accept, T0 + 20).push_after(
        EventId::all_zeros(),
        &w.escrow,
        Action::Secure,
        T0 + 40,
    );
    add(
        "wrong_prev",
        "core/secure points at an event that is not the tip",
        c,
        Some("accepted"),
        false,
        &["wrong prev"],
        None,
    );

    let mut c = secured(&w);
    let accept_again = c.sign(c.tip, &w.agent, &Action::Accept, T0 + 50);
    c.actions.push(accept_again.clone());
    c.actions.push(accept_again);
    add(
        "replayed_action",
        "a second core/accept, sent twice",
        c,
        Some("secured"),
        false,
        &["replayed action", "duplicate event id"],
        None,
    );

    let mut c = secured(&w);
    let secure_id = c.tip;
    c.side(secure_id, &w.customer, paid(), T0 + 100).side(
        secure_id,
        &w.customer,
        Action::OpenDispute { class: None },
        T0 + 101,
    );
    add(
        "fork",
        "two valid actions after core/secure: both kept, chain frozen",
        c,
        Some("secured"),
        true,
        &[],
        None,
    );

    let mut c = happy(&w);
    c.push(&w.customer, paid(), T0 + 300);
    add(
        "action_after_terminal",
        "an action after core/settle",
        c,
        Some("settled"),
        false,
        &["after terminal state"],
        None,
    );

    let mut c = secured(&w);
    c.push(&w.escrow, Action::Settle, T0 + 60);
    add(
        "settle_before_authorise",
        "core/settle before settlement was authorised",
        c,
        Some("secured"),
        false,
        &["settle needs state settlement_authorized"],
        None,
    );

    let mut c = Chain::new(&w);
    c.descriptor = descriptor_event(&w, T0 - 1);
    c.root = root_event(&w, &c.descriptor, BTreeMap::new());
    c.tip = c.root.id;
    add(
        "expired_descriptor",
        "the pinned descriptor had already expired when the root was made",
        c,
        None,
        false,
        &[],
        Some("expired"),
    );

    let mut c = Chain::new(&w);
    let mut commitments = BTreeMap::new();
    commitments.insert(
        "private_terms".to_string(),
        Commitment::over(b"the agreed private terms"),
    );
    c.root = root_event(&w, &c.descriptor, commitments);
    c.tip = c.root.id;
    c.committed
        .insert("private_terms".into(), "other bytes".into());
    add(
        "bad_commitment_digest",
        "the committed bytes do not match the root digest",
        c,
        None,
        false,
        &[],
        Some("does not match"),
    );

    out
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.json"))
}

#[test]
#[ignore = "rewrites the fixture files"]
fn regenerate_fixtures() {
    for (name, fixture) in fixtures() {
        let json = serde_json::to_string_pretty(&fixture).expect("json");
        std::fs::write(path(name), json + "\n").expect("write fixture");
    }
}

fn check(name: &str) {
    let text = std::fs::read_to_string(path(name)).expect("fixture file exists");
    let fixture: Fixture = serde_json::from_str(&text).expect("fixture parses");
    let want = &fixture.expect;
    let report = match fixture.bundle.validate() {
        Ok(report) => {
            assert!(
                want.root_error.is_none(),
                "{name}: the root should have been refused"
            );
            report
        }
        Err(e) => {
            let wanted = want
                .root_error
                .as_deref()
                .unwrap_or_else(|| panic!("{name}: unexpected root error: {e}"));
            assert!(
                e.0.contains(wanted),
                "{name}: root error was `{e}`, wanted `{wanted}`"
            );
            return;
        }
    };
    assert_eq!(
        Some(report.state.phase.as_str().to_string()),
        want.state,
        "{name}: state"
    );
    assert_eq!(report.forked, want.forked, "{name}: forked");
    let got: Vec<&str> = report.rejections().collect();
    assert_eq!(
        got.len(),
        want.rejected.len(),
        "{name}: rejections were {got:?}"
    );
    for needle in &want.rejected {
        assert!(
            got.iter().any(|g| g.contains(needle.as_str())),
            "{name}: no rejection with `{needle}` in {got:?}"
        );
    }
}

#[test]
fn valid_happy_chain() {
    check("valid_happy_chain");
}
#[test]
fn valid_refund_chain() {
    check("valid_refund_chain");
}
#[test]
fn valid_dispute_chain() {
    check("valid_dispute_chain");
}
#[test]
fn unauthorised_signer_is_rejected() {
    check("unauthorised_signer");
}
#[test]
fn wrong_prev_is_rejected() {
    check("wrong_prev");
}
#[test]
fn replayed_action_is_rejected() {
    check("replayed_action");
}
#[test]
fn two_actions_after_one_prev_is_a_fork() {
    check("fork");
}
#[test]
fn action_after_terminal_state_is_rejected() {
    check("action_after_terminal");
}
#[test]
fn settle_before_authorise_is_rejected() {
    check("settle_before_authorise");
}
#[test]
fn expired_descriptor_refuses_the_root() {
    check("expired_descriptor");
}
#[test]
fn bad_commitment_digest_refuses_the_root() {
    check("bad_commitment_digest");
}

#[test]
fn every_fixture_file_is_tested() {
    let names: Vec<_> = fixtures().iter().map(|(n, _)| *n).collect();
    let files = std::fs::read_dir(path("x").parent().expect("dir"))
        .expect("fixture dir")
        .count();
    assert_eq!(files, names.len());
}

#[test]
fn a_stranger_cannot_fork_or_freeze_the_chain() {
    let w = world();
    let mut c = secured(&w);
    let tip = c.tip;
    c.side(tip, &keys(9), paid(), T0 + 70);
    c.push(&w.customer, paid(), T0 + 100);
    let report = c.bundle().validate().expect("valid root");
    assert!(!report.forked);
    assert_eq!(report.state.phase, Phase::FiatSent);
}

#[test]
fn an_open_dispute_freezes_ordinary_progress() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.customer, Action::OpenDispute { class: None }, T0 + 60)
        .push(&w.customer, paid(), T0 + 70);
    let report = c.bundle().validate().expect("valid root");
    assert!(report.state.disputed);
    assert!(report.rejections().any(|r| r.contains("disputed")));
}

#[test]
fn fiat_sent_after_the_deadline_is_rejected() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.customer, paid(), PAY_BY);
    let report = c.bundle().validate().expect("valid root");
    assert_eq!(report.state.phase, Phase::Secured);
    assert!(report.rejections().any(|r| r.contains("after fiat_pay_by")));
}

#[test]
fn refund_cannot_be_authorised_before_the_deadline() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.agent, Action::AuthorizeRefund, PAY_BY - 1);
    let report = c.bundle().validate().expect("valid root");
    assert!(report.rejections().any(|r| r.contains("has not passed")));
}

#[test]
fn confirmation_must_carry_the_same_payment_reference() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.customer, paid(), T0 + 100).push(
        &w.agent,
        Action::FiatConfirmed {
            payment_reference: "other".into(),
        },
        T0 + 150,
    );
    let report = c.bundle().validate().expect("valid root");
    assert!(report.rejections().any(|r| r.contains("does not match")));
}

#[test]
fn a_dispute_cannot_authorise_money_that_was_never_secured() {
    let w = world();
    let mut c = Chain::new(&w);
    c.push(&w.agent, Action::Accept, T0 + 20)
        .push(
            &w.customer,
            Action::OpenDispute {
                class: Some("escrow_not_secured".into()),
            },
            T0 + 30,
        )
        .push(
            &w.resolver,
            Action::ResolveDispute {
                policy: "p".into(),
                effect: Effect::AuthorizeSettlement,
            },
            T0 + 40,
        );
    let report = c.bundle().validate().expect("valid root");
    assert!(report.state.disputed);
    assert!(report.rejections().any(|r| r.contains("never secured")));
}

#[test]
fn unsupported_dispute_effect_is_rejected() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.customer, Action::OpenDispute { class: None }, T0 + 60)
        .push(
            &w.resolver,
            Action::ResolveDispute {
                policy: "p".into(),
                effect: Effect::Cancel,
            },
            T0 + 70,
        );
    let report = c.bundle().validate().expect("valid root");
    assert!(report.rejections().any(|r| r.contains("does not support")));
}

#[test]
fn only_the_resolver_resolves() {
    let w = world();
    let mut c = secured(&w);
    c.push(&w.customer, Action::OpenDispute { class: None }, T0 + 60)
        .push(
            &w.escrow,
            Action::ResolveDispute {
                policy: "p".into(),
                effect: Effect::AuthorizeRefund,
            },
            T0 + 70,
        );
    let report = c.bundle().validate().expect("valid root");
    assert!(
        report
            .rejections()
            .any(|r| r.contains("unauthorised signer"))
    );
}

#[test]
fn unknown_action_data_is_rejected() {
    let w = world();
    let c = secured(&w);
    let tags = vec![
        vec![
            "e".to_string(),
            c.root.id.to_hex(),
            String::new(),
            "root".to_string(),
        ],
        vec![
            "e".to_string(),
            c.tip.to_hex(),
            String::new(),
            "prev".to_string(),
        ],
    ];
    let content = r#"{"version":2,"action":"core/settle","data":{"amount":"1"}}"#;
    let ev = nostr::EventBuilder::new(nostr::Kind::Custom(7301), content)
        .tags(tags.into_iter().map(|t| nostr::Tag::parse(t).expect("tag")))
        .sign_with_keys(&w.escrow)
        .expect("sign");
    let err = action::parse(&ev).expect_err("extra data field");
    assert!(err.0.contains("unexpected data field"));
}

#[test]
fn a_tampered_event_is_rejected() {
    let w = world();
    let mut c = secured(&w);
    let mut bad = c.sign(c.tip, &w.customer, &paid(), T0 + 100);
    bad.content = bad.content.replace("pay-0001", "pay-0002");
    c.actions.push(bad);
    let report = c.bundle().validate().expect("valid root");
    assert!(
        report
            .rejections()
            .any(|r| r.contains("bad event id or signature"))
    );
    assert_eq!(report.state.phase, Phase::Secured);
}

#[test]
fn rejected_steps_are_never_listed_as_accepted() {
    let w = world();
    let report = happy(&w).bundle().validate().expect("valid root");
    assert!(
        report
            .steps
            .iter()
            .all(|s| matches!(s.verdict, Verdict::Accepted(_)))
    );
    assert_eq!(report.steps.len(), 6);
}

#[test]
fn schema_url_safety() {
    use pontmore_core::descriptor::https_host;
    assert!(https_host("https://example.com/x.yaml").is_ok());
    assert!(https_host("http://example.com/x.yaml").is_err());
    assert!(https_host("https://127.0.0.1/x.yaml").is_err());
    assert!(https_host("https://localhost:8080/x.yaml").is_err());
    assert!(https_host("https://10.1.2.3/x.yaml").is_err());
    assert!(https_host("https://[::1]/x.yaml").is_err());
    assert!(https_host("https://user:pw@example.com/x.yaml").is_err());
}
