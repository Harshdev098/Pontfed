//! Secret keys live in a local, git-ignored folder. They are never logged.

use std::path::Path;

use anyhow::{Context, Result};
use nostr::{Keys, PublicKey, SecretKey};

pub fn load_or_create(path: &Path) -> Result<Keys> {
    if let Ok(hex) = std::fs::read_to_string(path) {
        let secret = SecretKey::from_hex(hex.trim()).context("key file is not a hex secret key")?;
        return Ok(Keys::new(secret));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let keys = Keys::generate();
    std::fs::write(path, keys.secret_key().to_secret_hex())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(keys)
}

/// Accepts hex or npub.
pub fn parse_pubkey(s: &str) -> Result<PublicKey> {
    PublicKey::parse(s.trim()).with_context(|| format!("not a public key: {s}"))
}

/// First 8 hex characters, for readable output.
pub fn short(pubkey: &PublicKey) -> String {
    pubkey.to_hex()[..8].to_string()
}
