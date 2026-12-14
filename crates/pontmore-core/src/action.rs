//! Coordination actions (kind 7301): the kernel `core/` set and the two
//! `swap/` actions.

use nostr::{Event, EventId, Keys};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{KIND_ACTION, Result, ensure, event, invalid};

pub const DISPUTE_CLASSES: [&str; 7] = [
    "fiat_not_received",
    "incorrect_fiat_amount",
    "payment_reference_invalid",
    "escrow_not_secured",
    "bitcoin_not_released",
    "conflicting_confirmation",
    "timeout",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Resume,
    AuthorizeSettlement,
    AuthorizeRefund,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

impl Evidence {
    pub fn opaque(value: impl Into<String>) -> Self {
        Self {
            kind: "opaque".into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Accept,
    Decline,
    Secure,
    FiatSent { payment_reference: String },
    FiatConfirmed { payment_reference: String },
    AuthorizeSettlement,
    Settle,
    AuthorizeRefund,
    Refund,
    Cancel,
    Expire,
    OpenDispute { class: Option<String> },
    ResolveDispute { policy: String, effect: Effect },
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::Accept => "core/accept",
            Action::Decline => "core/decline",
            Action::Secure => "core/secure",
            Action::FiatSent { .. } => "swap/fiat_sent",
            Action::FiatConfirmed { .. } => "swap/fiat_confirmed",
            Action::AuthorizeSettlement => "core/authorize_settlement",
            Action::Settle => "core/settle",
            Action::AuthorizeRefund => "core/authorize_refund",
            Action::Refund => "core/refund",
            Action::Cancel => "core/cancel",
            Action::Expire => "core/expire",
            Action::OpenDispute { .. } => "core/open_dispute",
            Action::ResolveDispute { .. } => "core/resolve_dispute",
        }
    }

    fn data(&self) -> Map<String, Value> {
        let value = match self {
            Action::FiatSent { payment_reference }
            | Action::FiatConfirmed { payment_reference } => {
                json!({ "payment_reference": payment_reference })
            }
            Action::OpenDispute { class: Some(class) } => json!({ "class": class }),
            Action::ResolveDispute { policy, effect } => {
                json!({ "policy": policy, "effect": effect })
            }
            _ => json!({}),
        };
        value.as_object().cloned().unwrap_or_default()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    version: u32,
    action: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    data: Map<String, Value>,
}

#[derive(Debug, Clone)]
pub struct Parsed {
    pub root: EventId,
    pub prev: EventId,
    pub action: Action,
    pub evidence: Vec<Evidence>,
}

pub fn build(
    keys: &Keys,
    root: EventId,
    prev: EventId,
    action: &Action,
    evidence: &[Evidence],
    created_at: u64,
) -> Result<Event> {
    let mut data = action.data();
    if !evidence.is_empty() {
        data.insert("evidence".into(), json!(evidence));
    }
    let content = Content {
        version: 2,
        action: action.name().into(),
        data,
    };
    let tags = vec![
        event::strings(&["e", &root.to_hex(), "", "root"]),
        event::strings(&["e", &prev.to_hex(), "", "prev"]),
    ];
    let json = serde_json::to_string(&content).map_err(invalid)?;
    event::sign(keys, KIND_ACTION, json, tags, created_at)
}

/// Checks id, signature, references and the data schema. Authority and state
/// are the chain's job.
pub fn parse(ev: &Event) -> Result<Parsed> {
    event::verify(ev, KIND_ACTION)?;
    let e: Vec<_> = event::tags(ev, "e").collect();
    ensure!(e.len() == 2, "an action needs exactly two e tags");
    let marked = |marker: &str| -> Result<EventId> {
        let tag = e
            .iter()
            .find(|t| t.get(3).is_some_and(|m| m == marker))
            .ok_or_else(|| invalid(format!("missing {marker} reference")))?;
        EventId::from_hex(&tag[1]).map_err(invalid)
    };
    let (root, prev) = (marked("root")?, marked("prev")?);

    let content: Content =
        serde_json::from_str(&ev.content).map_err(|e| invalid(format!("action content: {e}")))?;
    ensure!(content.version == 2, "unsupported action version");
    let mut data = content.data;
    let evidence = take_evidence(&mut data)?;
    let action = parse_action(&content.action, &mut data)?;
    ensure!(
        data.is_empty(),
        "unexpected data field(s) for {}: {}",
        content.action,
        data.keys().cloned().collect::<Vec<_>>().join(", ")
    );
    Ok(Parsed {
        root,
        prev,
        action,
        evidence,
    })
}

fn take_evidence(data: &mut Map<String, Value>) -> Result<Vec<Evidence>> {
    let Some(value) = data.remove("evidence") else {
        return Ok(vec![]);
    };
    let evidence: Vec<Evidence> = serde_json::from_value(value).map_err(invalid)?;
    for item in &evidence {
        ensure!(
            matches!(item.kind.as_str(), "event" | "commitment" | "opaque"),
            "unknown evidence type {}",
            item.kind
        );
    }
    Ok(evidence)
}

fn parse_action(name: &str, data: &mut Map<String, Value>) -> Result<Action> {
    let mut text = |key: &str| -> Result<Option<String>> {
        match data.remove(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(invalid(format!("{key} must be a string"))),
        }
    };
    let mut required =
        |key: &str| text(key)?.ok_or_else(|| invalid(format!("{name} needs data.{key}")));
    Ok(match name {
        "core/accept" => Action::Accept,
        "core/decline" => Action::Decline,
        "core/secure" => Action::Secure,
        "swap/fiat_sent" => Action::FiatSent {
            payment_reference: opaque(required("payment_reference")?)?,
        },
        "swap/fiat_confirmed" => Action::FiatConfirmed {
            payment_reference: opaque(required("payment_reference")?)?,
        },
        "core/authorize_settlement" => Action::AuthorizeSettlement,
        "core/settle" => Action::Settle,
        "core/authorize_refund" => Action::AuthorizeRefund,
        "core/refund" => Action::Refund,
        "core/cancel" => Action::Cancel,
        "core/expire" => Action::Expire,
        "core/open_dispute" => {
            let class = text("class")?;
            if let Some(class) = &class {
                ensure!(
                    DISPUTE_CLASSES.contains(&class.as_str()),
                    "unknown dispute class {class}"
                );
            }
            Action::OpenDispute { class }
        }
        "core/resolve_dispute" => {
            let policy = required("policy")?;
            ensure!(!policy.is_empty(), "empty resolution policy");
            let effect = required("effect")?;
            Action::ResolveDispute {
                policy,
                effect: serde_json::from_value(Value::String(effect))
                    .map_err(|_| invalid("unknown resolution effect"))?,
            }
        }
        other => return Err(invalid(format!("unsupported action {other}"))),
    })
}

/// A heuristic for "safe opaque identifier": short, no spaces or free text.
fn opaque(reference: String) -> Result<String> {
    ensure!(
        (1..=128).contains(&reference.len())
            && reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":_-.".contains(&b)),
        "payment_reference must be a short opaque identifier"
    );
    Ok(reference)
}
