//! Signed, expiring quotes. The signature covers the SHA-256 of the exact
//! quote bytes. Nobody re-serialises anything: the bytes travel as base64 and
//! are hashed and verified as received.

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nostr::hashes::{Hash, sha256};
use nostr::secp256k1::{Message, schnorr::Signature};
use nostr::{Keys, PublicKey};
use serde::{Deserialize, Serialize};

use crate::api::QuoteResponse;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quote {
    pub version: u32,
    pub federation_id: String,
    pub invite_code: String,
    pub arbiter_key: String,
    pub arbiter_fee_msat: u64,
    pub fee_keys: Vec<String>,
    pub amount_msat: u64,
    pub fallback: String,
    pub valid_until: u64,
}

fn digest(bytes: &[u8]) -> sha256::Hash {
    sha256::Hash::hash(bytes)
}

/// Returns the exact bytes and the response that carries them.
pub fn sign(keys: &Keys, quote: &Quote) -> Result<(Vec<u8>, QuoteResponse)> {
    let bytes = serde_json::to_vec(quote)?;
    let signature = keys.sign_schnorr(&Message::from_digest(digest(&bytes).to_byte_array()));
    let response = QuoteResponse {
        quote_b64: STANDARD.encode(&bytes),
        signature: signature.to_string(),
    };
    Ok((bytes, response))
}

/// Decodes `quote_b64`, checks the signature over the decoded bytes, and only
/// then parses them. Returns the exact bytes too, for the root commitment.
pub fn verify_quote(
    signer: &PublicKey,
    quote_b64: &str,
    signature: &str,
) -> Result<(Vec<u8>, Quote)> {
    let bytes = STANDARD.decode(quote_b64).context("quote is not base64")?;
    let signature: Signature = signature.parse().context("bad quote signature")?;
    let message = Message::from_digest(digest(&bytes).to_byte_array());
    if nostr::SECP256K1
        .verify_schnorr(&signature, &message, &signer.xonly()?)
        .is_err()
    {
        bail!("quote signature does not verify under the operator escrow key");
    }
    let quote = serde_json::from_slice(&bytes).context("quote is not valid quote JSON")?;
    Ok((bytes, quote))
}

/// SHA-256 of the quote bytes, hex. Equal to the root's commitment digest.
pub fn digest_hex(bytes: &[u8]) -> String {
    digest(bytes).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote() -> Quote {
        Quote {
            version: 1,
            federation_id: "fed".into(),
            invite_code: "fed1x".into(),
            arbiter_key: "02aa".into(),
            arbiter_fee_msat: 500_000,
            fee_keys: vec!["02bb".into()],
            amount_msat: 60_000_000,
            fallback: "refund".into(),
            valid_until: 2_000_000_000,
        }
    }

    #[test]
    fn signed_quote_verifies_against_signature_and_digest() {
        let keys = Keys::generate();
        let (bytes, response) = sign(&keys, &quote()).expect("sign");
        let (got, parsed) =
            verify_quote(&keys.public_key(), &response.quote_b64, &response.signature)
                .expect("verify");
        assert_eq!(got, bytes);
        assert_eq!(parsed, quote());
        assert_eq!(digest_hex(&bytes), digest(&bytes).to_string());
    }

    #[test]
    fn quote_signed_by_someone_else_is_refused() {
        let (_, response) = sign(&Keys::generate(), &quote()).expect("sign");
        let other = Keys::generate().public_key();
        assert!(verify_quote(&other, &response.quote_b64, &response.signature).is_err());
    }

    #[test]
    fn a_reserialised_quote_does_not_verify() {
        let keys = Keys::generate();
        let (_, response) = sign(&keys, &quote()).expect("sign");
        let bytes = STANDARD.decode(&response.quote_b64).expect("b64");
        let pretty = serde_json::to_vec_pretty(
            &serde_json::from_slice::<serde_json::Value>(&bytes).expect("json"),
        )
        .expect("pretty");
        assert!(
            verify_quote(
                &keys.public_key(),
                &STANDARD.encode(pretty),
                &response.signature
            )
            .is_err()
        );
    }
}
