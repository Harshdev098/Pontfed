//! Finds an escrow service the way PIP-00 and PIP-01 describe, and checks it
//! before anything is trusted: agent definition, descriptor, then the OpenAPI
//! schema (with fetch-safety checks), then the operator identities.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use nostr::{Event, PublicKey};
use nostr_io::relay::Relay;
use operator::api::Info;
use pontmore_core::descriptor::{self, Descriptor, https_host, is_unsafe_ip};
use pontmore_core::{ESCROW_TYPE, KIND_AGENT, KIND_DESCRIPTOR, NETWORK, agent};

use crate::ctx::Global;
use crate::util::now;

const MAX_SCHEMA_BYTES: usize = 256 * 1024;

pub struct Discovered {
    pub descriptor_event: Event,
    pub descriptor: Descriptor,
    pub operator_url: String,
    pub info: Info,
}

pub fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?)
}

/// PIP-00: the agent's definition, then the descriptor it points at.
pub async fn discover_agent(relay: &Relay, g: &Global, agent_pk: PublicKey) -> Result<Discovered> {
    let def_event = relay
        .current(KIND_AGENT, agent_pk, "agent")
        .await?
        .context("that agent has not published a definition (kind 30360)")?;
    let def = agent::parse(&def_event)?;
    if !def.capabilities.iter().any(|c| c == pontmore_core::PROFILE) {
        bail!("the agent does not declare {}", pontmore_core::PROFILE);
    }
    let (publisher, d) = def
        .escrow
        .context("the agent definition names no escrow descriptor")?;
    let descriptor_event = relay
        .current(KIND_DESCRIPTOR, publisher, &d)
        .await?
        .context("the escrow descriptor is not on the relay")?;
    discover_descriptor(g, descriptor_event).await
}

/// PIP-01 selection and schema validation for one descriptor event.
pub async fn discover_descriptor(g: &Global, descriptor_event: Event) -> Result<Discovered> {
    let descriptor = descriptor::parse(&descriptor_event)?;
    descriptor.ensure_selectable(now(), ESCROW_TYPE, NETWORK)?;
    let schema = descriptor
        .content
        .service
        .as_ref()
        .map(|s| &s.schema)
        .context("this flow needs service.schema, but the descriptor has none")?;
    if schema.kind != "openapi" {
        bail!("unsupported schema type {}", schema.kind);
    }
    let text = fetch_schema(&schema.url, g.allow_local_schema).await?;
    let operator_url = check_schema(&text, g)?;

    let info: Info = http()?
        .get(format!("{operator_url}/v1/info"))
        .send()
        .await
        .with_context(|| format!("cannot reach the operator at {operator_url}"))?
        .error_for_status()?
        .json()
        .await?;
    if info.escrow_pubkey != descriptor.publisher.to_hex() {
        bail!("the operator's escrow key is not the descriptor publisher");
    }
    if info.descriptor_coordinate != descriptor.coordinate() {
        bail!("the operator serves a different descriptor address");
    }
    Ok(Discovered {
        descriptor_event,
        descriptor,
        operator_url,
        info,
    })
}

/// PIP-01 fetch safety: https, no unsafe destination, bounded size, no
/// redirects. `--allow-local-schema` switches the first two off and says so.
async fn fetch_schema(url: &str, allow_local: bool) -> Result<String> {
    if allow_local {
        println!(
            "WARNING: --allow-local-schema: fetching {url} is NON-CONFORMANT with PIP-01 (local demo only)"
        );
    } else {
        let host = https_host(url)?;
        let port = 443;
        for addr in tokio::net::lookup_host((host, port)).await? {
            if is_unsafe_ip(addr.ip()) {
                bail!("schema host {host} resolves to an unsafe address");
            }
        }
    }
    let response = http()?
        .get(url)
        .send()
        .await
        .with_context(|| format!("cannot fetch the schema at {url}"))?;
    if !response.status().is_success() {
        bail!("schema fetch answered {}", response.status());
    }
    let kind = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if !(kind.contains("yaml") || kind.contains("json") || kind.contains("text")) {
        bail!("unexpected schema content type {kind}");
    }
    let bytes = response.bytes().await?;
    if bytes.len() > MAX_SCHEMA_BYTES {
        bail!("schema is larger than {MAX_SCHEMA_BYTES} bytes");
    }
    String::from_utf8(bytes.to_vec()).context("schema is not UTF-8")
}

/// Checks the schema describes the service this flow needs. Returns the
/// operator base URL.
fn check_schema(text: &str, g: &Global) -> Result<String> {
    let doc: serde_json::Value =
        serde_yaml_ng::from_str(text).context("schema is not valid YAML")?;
    if !doc["openapi"].as_str().is_some_and(|v| v.starts_with("3.")) {
        bail!("schema is not OpenAPI 3");
    }
    if doc["info"]["version"] != "1.0.0" {
        bail!("unsupported schema version {}", doc["info"]["version"]);
    }
    let ext = &doc["info"]["x-pontmore"];
    if ext["escrow_type"] != ESCROW_TYPE {
        bail!("schema is not for {ESCROW_TYPE}");
    }
    if ext["dispute_effects"] != serde_json::json!(["authorize_settlement", "authorize_refund"]) {
        bail!("schema supports dispute effects this client does not expect");
    }
    for path in [
        "/v1/info",
        "/v1/quotes",
        "/v1/escrows",
        "/v1/escrows/{escrow_id}",
    ] {
        if doc["paths"][path].is_null() {
            bail!("schema lacks {path}");
        }
    }
    let url = match &g.operator_url {
        Some(url) => url.clone(),
        None => doc["servers"][0]["url"]
            .as_str()
            .context("schema names no server")?
            .to_string(),
    };
    Ok(url.trim_end_matches('/').to_string())
}
