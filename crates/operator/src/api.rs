//! Request and response bodies of the operator HTTP API. The OpenAPI file in
//! `openapi/` is the contract; these are its Rust mirror.

use escrow_adapter::ContractView;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Info {
    pub version: String,
    pub experimental: bool,
    pub federation_id: String,
    /// Nostr key: publishes the descriptor and `core/secure|settle|refund`,
    /// and signs quotes.
    pub escrow_pubkey: String,
    /// Nostr key: publishes `core/resolve_dispute`. A different key.
    pub resolver_pubkey: String,
    /// Fedimint key (33 bytes) the arbiter signs rulings with.
    pub arbiter_key: String,
    pub arbiter_fee_key: String,
    pub relay: String,
    pub descriptor_coordinate: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct QuoteRequest {
    pub amount_sats: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteResponse {
    /// The exact quote bytes, base64. Hash and verify these, never a
    /// re-serialised object.
    pub quote_b64: String,
    /// BIP-340 signature (hex) by the operator escrow key over SHA-256 of the
    /// decoded bytes.
    pub signature: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub coordination_id: String,
    pub escrow_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub status: String,
    pub secure_event_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EscrowStatusResponse {
    pub contract: ContractView,
    pub claim_pool: Vec<ClaimEntry>,
    pub federation_time: u64,
    pub coordination_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ClaimEntry {
    pub key: String,
    pub amount_msat: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
    #[serde(default)]
    pub reasons: Vec<String>,
}
