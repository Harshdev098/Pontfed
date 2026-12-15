use std::time::Duration;

use anyhow::{Context, Result, bail};
use nostr::{Event, EventId, Filter, Kind, PublicKey};
use nostr_sdk::Client;
use pontmore_core::chain::Bundle;
use pontmore_core::{KIND_ACTION, KIND_DESCRIPTOR, KIND_ROOT, root};

pub struct Relay {
    client: Client,
}

impl Relay {
    pub async fn connect(url: &str) -> Result<Self> {
        let client = Client::default();
        client
            .add_relay(url)
            .await
            .with_context(|| format!("bad relay url {url}"))?;
        client.connect().await;
        client.wait_for_connection(Duration::from_secs(5)).await;
        Ok(Self { client })
    }

    pub async fn publish(&self, event: &Event) -> Result<()> {
        let out = self.client.send_event(event).await?;
        if out.success.is_empty() {
            bail!("the relay refused the event: {:?}", out.failed);
        }
        Ok(())
    }

    pub async fn fetch(&self, filter: Filter) -> Result<Vec<Event>> {
        let events = self
            .client
            .fetch_events(filter, Duration::from_secs(5))
            .await?;
        Ok(events.into_iter().collect())
    }

    /// The newest event at a replaceable address (what PIP-01 calls "current").
    pub async fn current(&self, kind: u16, author: PublicKey, d: &str) -> Result<Option<Event>> {
        let filter = Filter::new()
            .kind(Kind::Custom(kind))
            .author(author)
            .identifier(d);
        Ok(self
            .fetch(filter)
            .await?
            .into_iter()
            .max_by_key(|e| e.created_at))
    }

    pub async fn by_id(&self, id: EventId) -> Result<Option<Event>> {
        Ok(self.fetch(Filter::new().id(id)).await?.into_iter().next())
    }

    /// The root, the descriptor revision it pins, and every action naming it.
    pub async fn chain(&self, root_id: EventId) -> Result<Bundle> {
        let root_event = self
            .fetch(Filter::new().id(root_id).kind(Kind::Custom(KIND_ROOT)))
            .await?
            .into_iter()
            .next()
            .context("root event not found on the relay")?;
        let parsed = root::parse(&root_event)?;
        let descriptor = self
            .by_id(parsed.descriptor_id)
            .await?
            .with_context(|| {
                format!(
                    "descriptor revision {} is gone from the relay (kind {KIND_DESCRIPTOR} is replaceable)",
                    parsed.descriptor_id
                )
            })?;
        let actions = self
            .fetch(Filter::new().kind(Kind::Custom(KIND_ACTION)).event(root_id))
            .await?;
        Ok(Bundle {
            descriptor,
            root: root_event,
            actions,
            committed: Default::default(),
        })
    }

    pub async fn close(self) {
        self.client.shutdown().await;
    }
}
