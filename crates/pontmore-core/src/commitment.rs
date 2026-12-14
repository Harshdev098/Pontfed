//! PIP-02 `sha256-bytes@1`: hash the exact bytes, never a re-serialisation.

use nostr::hashes::{Hash, sha256};
use serde::{Deserialize, Serialize};

use crate::{Result, ensure};

pub const ALGORITHM: &str = "sha256-bytes@1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commitment {
    pub algorithm: String,
    pub digest: String,
}

impl Commitment {
    pub fn over(bytes: &[u8]) -> Self {
        Self {
            algorithm: ALGORITHM.into(),
            digest: format!("sha256:{}", sha256::Hash::hash(bytes)),
        }
    }

    pub fn check_format(&self) -> Result<()> {
        ensure!(
            self.algorithm == ALGORITHM,
            "unsupported commitment algorithm {}",
            self.algorithm
        );
        let hex = self.digest.strip_prefix("sha256:").unwrap_or_default();
        ensure!(
            hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "commitment digest must be sha256:<64 lowercase hex>"
        );
        Ok(())
    }

    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        self.check_format()?;
        ensure!(
            *self == Self::over(bytes),
            "commitment digest does not match the committed bytes"
        );
        Ok(())
    }
}
