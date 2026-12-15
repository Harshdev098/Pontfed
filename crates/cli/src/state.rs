//! What an actor must remember between commands. Local files, git-ignored.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use operator::api::Info;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub struct Local {
    pub quote: Option<SavedQuote>,
    pub coords: BTreeMap<String, CoordLocal>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedQuote {
    pub agent: String,
    pub operator_url: String,
    pub quote_b64: String,
    pub signature: String,
    pub info: Info,
    pub descriptor: nostr::Event,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CoordLocal {
    pub terms_b64: String,
    pub quote_b64: String,
    pub quote_signature: String,
    pub recipient_key: String,
    pub invite: String,
    pub operator_url: String,
    pub escrow_id: Option<String>,
}

impl Local {
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("state.json"), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}
