//! Global options and the per-actor context (keys, relay, wallet).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use escrow_adapter::Wallet;
use nostr::{EventId, Keys};
use nostr_io::keys;
use nostr_io::relay::Relay;
use pontmore_core::chain::{Bundle, Phase, Report};

use crate::state::Local;
use crate::util;

pub struct Global {
    pub data: PathBuf,
    pub relay: Option<String>,
    pub allow_local_schema: bool,
    pub operator_url: Option<String>,
}

impl Global {
    pub fn relay_url(&self) -> Result<String> {
        match &self.relay {
            Some(url) => Ok(url.clone()),
            None => std::fs::read_to_string(self.data.join("relay.txt"))
                .map(|s| s.trim().to_string())
                .context("relay.txt not found: is `pontfed-devnet` running? (or pass --relay)"),
        }
    }

    pub fn invite(&self) -> Result<String> {
        util::read_invite(&self.data)
    }
}

pub struct Actor {
    pub keys: Keys,
    pub relay: Relay,
    pub dir: PathBuf,
}

impl Actor {
    pub async fn new(g: &Global, name: &'static str) -> Result<Self> {
        let dir = g.data.join(name);
        Ok(Self {
            keys: keys::load_or_create(&dir.join("nostr.key"))?,
            relay: Relay::connect(&g.relay_url()?).await?,
            dir,
        })
    }

    pub async fn wallet(&self, invite: &str) -> Result<Wallet> {
        let wallet = Wallet::open(&self.dir.join("fedimint"), invite).await?;
        wallet.wait_for_federation_time().await?;
        Ok(wallet)
    }

    pub fn local(&self) -> Local {
        Local::load(&self.dir)
    }

    pub fn save(&self, local: &Local) -> Result<()> {
        local.save(&self.dir)
    }

    /// The chain as the relay holds it, replayed.
    pub async fn report(&self, root: EventId) -> Result<(Bundle, Report)> {
        let bundle = self.relay.chain(root).await?;
        let report = bundle.validate()?;
        Ok((bundle, report))
    }

    /// Polls until the chain reaches `phase` (undisputed), up to `secs`.
    pub async fn wait_phase(&self, root: EventId, phase: Phase, secs: u64) -> Result<Report> {
        let deadline = util::now() + secs;
        loop {
            let (_, report) = self.report(root).await?;
            if report.state.phase == phase && !report.state.disputed {
                return Ok(report);
            }
            if report.forked || report.state.is_terminal() || util::now() >= deadline {
                bail!(
                    "waited for the chain to be {}, but it is {}{}",
                    phase.as_str(),
                    report.state.label(),
                    if report.forked { " (forked)" } else { "" }
                );
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

pub fn parse_root(s: &str) -> Result<EventId> {
    EventId::parse(s.trim()).with_context(|| format!("not a coordination id: {s}"))
}
