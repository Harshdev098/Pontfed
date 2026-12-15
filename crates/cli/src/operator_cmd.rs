//! `pontfed operator run`: the web service plus the watcher.

use std::net::SocketAddr;

use anyhow::{Result, bail};
use operator::{Config, Operator, serve, watch};

use crate::ctx::Global;

pub async fn run(
    g: &Global,
    listen: SocketAddr,
    schema_url: Option<String>,
    arbiter_fee_sats: u64,
) -> Result<()> {
    let schema_url = match schema_url {
        Some(url) => url,
        None if g.allow_local_schema => format!("http://{listen}/openapi.yaml"),
        None => bail!(
            "pass --schema-url https://... (PIP-01 needs https) or --allow-local-schema for the local demo"
        ),
    };
    if !schema_url.starts_with("https://") {
        println!(
            "WARNING: the schema URL is not https. NON-CONFORMANT with PIP-01, local demo only."
        );
    }
    let op = Operator::start(Config {
        data_dir: g.data.join("operator"),
        relay_url: g.relay_url()?,
        invite: g.invite()?,
        schema_url,
        arbiter_fee_msat: arbiter_fee_sats * 1000,
        quote_ttl_secs: 3_600,
    })
    .await?;
    let info = op.info()?;
    println!("EXPERIMENTAL operator. Test federation only.");
    println!("escrow key    {}", info.escrow_pubkey);
    println!("resolver key  {}", info.resolver_pubkey);
    println!("arbiter key   {}", info.arbiter_key);
    println!("descriptor    {}", info.descriptor_coordinate);
    println!("listening on  http://{listen}   (arbiter policy: DEMO PLACEHOLDER, not arbitration)");
    tokio::spawn(watch(op.clone()));
    serve(op, listen).await
}
