//! PIP-01 escrow descriptor (kind 30361).

use std::net::IpAddr;

use nostr::{Event, EventId, Keys, PublicKey};
use serde::{Deserialize, Serialize};

use crate::{KIND_DESCRIPTOR, Result, ensure, event, invalid};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub version: u32,
    pub escrow_type: String,
    pub networks: Vec<String>,
    pub expires_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<Service>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub schema: Schema,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schema {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct Descriptor {
    pub id: EventId,
    pub publisher: PublicKey,
    pub d: String,
    pub created_at: u64,
    pub content: Content,
}

pub fn build(keys: &Keys, d: &str, content: &Content, created_at: u64) -> Result<Event> {
    let mut tags = vec![event::strings(&["d", d])];
    for network in &content.networks {
        tags.push(event::strings(&[
            "t",
            &format!("pontmore-network:{network}"),
        ]));
    }
    let json = serde_json::to_string(content).map_err(invalid)?;
    event::sign(keys, KIND_DESCRIPTOR, json, tags, created_at)
}

pub fn parse(ev: &Event) -> Result<Descriptor> {
    event::verify(ev, KIND_DESCRIPTOR)?;
    let content: Content = serde_json::from_str(&ev.content)
        .map_err(|e| invalid(format!("descriptor content: {e}")))?;
    ensure!(!content.escrow_type.is_empty(), "empty escrow_type");
    ensure!(!content.networks.is_empty(), "descriptor lists no network");
    for tag in event::tags(ev, "t") {
        if let Some(network) = tag.get(1).and_then(|v| v.strip_prefix("pontmore-network:")) {
            ensure!(
                content.networks.iter().any(|n| n == network),
                "network tag {network} is not in content.networks"
            );
        }
    }
    let d = event::tags(ev, "d")
        .next()
        .and_then(|t| t.get(1))
        .ok_or_else(|| invalid("descriptor has no d tag"))?;
    Ok(Descriptor {
        id: ev.id,
        publisher: ev.pubkey,
        d: d.clone(),
        created_at: ev.created_at.as_secs(),
        content,
    })
}

impl Descriptor {
    pub fn coordinate(&self) -> String {
        format!("{KIND_DESCRIPTOR}:{}:{}", self.publisher, self.d)
    }

    /// PIP-01 selection rule apart from "is it the current revision", which
    /// only someone asking a relay can answer.
    pub fn ensure_selectable(&self, now: u64, escrow_type: &str, network: &str) -> Result<()> {
        ensure!(
            now < self.content.expires_at,
            "escrow descriptor has expired"
        );
        ensure!(
            self.content.escrow_type == escrow_type,
            "escrow type is {}, need {escrow_type}",
            self.content.escrow_type
        );
        ensure!(
            self.content.networks.iter().any(|n| n == network),
            "descriptor does not support network {network}"
        );
        Ok(())
    }
}

/// Loopback, private, link-local, multicast and unspecified addresses.
pub fn is_unsafe_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_unsafe_ip(v4.into()))
        }
    }
}

/// The string half of PIP-01 fetch safety. Returns the host so the caller can
/// also check what it resolves to.
pub fn https_host(url: &str) -> Result<&str> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| invalid("schema URL must be absolute https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    ensure!(
        !authority.contains('@'),
        "schema URL must not carry credentials"
    );
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    ensure!(!host.is_empty(), "schema URL has no host");
    ensure!(
        host != "localhost" && !host.ends_with(".localhost"),
        "schema URL points at localhost"
    );
    if let Ok(ip) = host.parse() {
        ensure!(!is_unsafe_ip(ip), "schema URL points at an unsafe address");
    }
    Ok(host)
}
