//! PIP-00 agent definition (kind 30360).

use std::collections::BTreeSet;

use nostr::{Event, Keys, PublicKey};
use serde::{Deserialize, Serialize};

use crate::{KIND_AGENT, KIND_DESCRIPTOR, Result, ensure, event, invalid};

const CAPABILITY_TAG: &str = "pontmore-capability:";

#[derive(Debug, Serialize, Deserialize)]
struct Content {
    version: u32,
    capabilities: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgentDefinition {
    pub pubkey: PublicKey,
    pub capabilities: Vec<String>,
    /// `(publisher, d)` of the referenced escrow descriptor.
    pub escrow: Option<(PublicKey, String)>,
}

pub fn build(
    keys: &Keys,
    capability: &str,
    escrow_coordinate: &str,
    created_at: u64,
) -> Result<Event> {
    let content = Content {
        version: 1,
        capabilities: vec![capability.into()],
    };
    let tags = vec![
        event::strings(&["d", "agent"]),
        event::strings(&["t", "agent"]),
        event::strings(&["t", &format!("{CAPABILITY_TAG}{capability}")]),
        event::strings(&["a", escrow_coordinate, "", "escrow"]),
    ];
    let json = serde_json::to_string(&content).map_err(invalid)?;
    event::sign(keys, KIND_AGENT, json, tags, created_at)
}

pub fn parse(ev: &Event) -> Result<AgentDefinition> {
    event::verify(ev, KIND_AGENT)?;
    let content: Content =
        serde_json::from_str(&ev.content).map_err(|e| invalid(format!("agent content: {e}")))?;
    ensure!(
        !content.capabilities.is_empty(),
        "agent declares no capability"
    );
    ensure!(event::tags(ev, "d").next().is_some(), "agent has no d tag");
    let topics: Vec<&str> = event::tags(ev, "t")
        .filter_map(|t| t.get(1).map(String::as_str))
        .collect();
    ensure!(topics.contains(&"agent"), "missing t=agent tag");
    let tagged: BTreeSet<&str> = topics
        .iter()
        .filter_map(|t| t.strip_prefix(CAPABILITY_TAG))
        .collect();
    let declared: BTreeSet<&str> = content.capabilities.iter().map(String::as_str).collect();
    ensure!(tagged == declared, "capability tags do not match content");

    let escrow = event::tags(ev, "a")
        .find(|t| t.get(3).is_some_and(|m| m == "escrow"))
        .map(|t| parse_coordinate(&t[1]))
        .transpose()?;
    Ok(AgentDefinition {
        pubkey: ev.pubkey,
        capabilities: content.capabilities,
        escrow,
    })
}

/// Splits `30361:<pubkey>:<d>`.
pub fn parse_coordinate(coordinate: &str) -> Result<(PublicKey, String)> {
    let mut parts = coordinate.splitn(3, ':');
    let kind = parts.next().unwrap_or_default();
    ensure!(
        kind == KIND_DESCRIPTOR.to_string(),
        "escrow reference is not a kind {KIND_DESCRIPTOR} coordinate"
    );
    let pubkey = PublicKey::from_hex(parts.next().unwrap_or_default()).map_err(invalid)?;
    let d = parts.next().ok_or_else(|| invalid("coordinate has no d"))?;
    Ok((pubkey, d.to_string()))
}
