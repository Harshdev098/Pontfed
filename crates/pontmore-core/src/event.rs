//! Small helpers around `nostr::Event`.

use nostr::{Event, EventBuilder, Keys, Kind, Tag, Timestamp};

use crate::{Result, ensure, invalid};

pub(crate) fn sign(
    keys: &Keys,
    kind: u16,
    content: String,
    tags: Vec<Vec<String>>,
    created_at: u64,
) -> Result<Event> {
    let tags = tags
        .into_iter()
        .map(Tag::parse)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(invalid)?;
    EventBuilder::new(Kind::Custom(kind), content)
        .tags(tags)
        // Without this the library drops the `p` tag naming the signer, which
        // would silently remove the proposer's role from a root.
        .allow_self_tagging()
        .custom_created_at(Timestamp::from(created_at))
        .sign_with_keys(keys)
        .map_err(invalid)
}

/// Checks the kind, the event id and the signature.
pub(crate) fn verify(event: &Event, kind: u16) -> Result<()> {
    ensure!(
        event.kind == Kind::Custom(kind),
        "expected kind {kind}, got {}",
        event.kind.as_u16()
    );
    event
        .verify()
        .map_err(|e| invalid(format!("bad event id or signature: {e}")))
}

/// All tags called `name`, as string slices.
pub(crate) fn tags<'a>(event: &'a Event, name: &'a str) -> impl Iterator<Item = &'a [String]> {
    event
        .tags
        .iter()
        .map(|t| t.as_slice())
        .filter(move |t| t.first().is_some_and(|n| n == name))
}

pub(crate) fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}
