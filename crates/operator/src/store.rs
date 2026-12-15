//! What the operator must remember across restarts: quotes it issued, which
//! escrow belongs to which coordination, and the last action it posted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::Result;
use nostr::Event;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub struct Data {
    /// quote digest (hex) -> quote_b64 issued under it
    pub quotes: BTreeMap<String, String>,
    /// coordination id (hex) -> registration
    pub registrations: BTreeMap<String, Registration>,
    /// An escrow id may secure exactly one coordination, ever.
    pub used_escrows: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Registration {
    pub escrow_id: String,
    pub posted: Option<Posted>,
}

/// The last action posted for a coordination. If the chain tip has not moved
/// past `prev` yet, the same event is sent again instead of a new one: two
/// different actions on one `prev` would fork the chain.
#[derive(Clone, Serialize, Deserialize)]
pub struct Posted {
    pub prev: String,
    pub action: String,
    pub event: Event,
}

pub struct Store {
    path: PathBuf,
    pub data: Data,
}

impl Store {
    pub fn open(path: PathBuf) -> Result<Self> {
        let data = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(_) => Data::default(),
        };
        Ok(Self { path, data })
    }

    pub fn save(&self) -> Result<()> {
        std::fs::write(&self.path, serde_json::to_string_pretty(&self.data)?)?;
        Ok(())
    }
}
