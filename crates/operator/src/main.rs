//! `pontfed-operator`: the one binary an escrow operator runs.
//!
//! It needs the federation invite code and a Nostr relay, and nothing else from
//! this repository. EXPERIMENTAL: test federations only.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::Parser;
use operator::{Config, Operator, serve, watch};

#[derive(Parser)]
#[command(
    version,
    about = "EXPERIMENTAL escrow operator: web service, watcher and demo arbiter. Test federations only."
)]
struct Args {
    /// Keys, the operator's Fedimint wallet and state live here. Back it up.
    #[arg(long, default_value = ".pontfed/operator")]
    data: PathBuf,
    /// Federation invite code (the federation must run the escrow module).
    #[arg(long, env = "PONTFED_INVITE")]
    invite: String,
    /// Nostr relay the operator publishes to and reads from.
    #[arg(long, env = "PONTFED_RELAY")]
    relay: String,
    #[arg(long, default_value = "127.0.0.1:7878")]
    listen: SocketAddr,
    /// https URL where openapi/fedimint-escrow-v1.0.0.yaml is hosted (a pinned,
    /// versioned URL: GitHub Pages or a tagged raw GitHub URL work).
    #[arg(long)]
    schema_url: Option<String>,
    /// Serve the schema from this process over http. NON-CONFORMANT with PIP-01.
    #[arg(long)]
    allow_local_schema: bool,
    #[arg(long, default_value_t = 500)]
    arbiter_fee_sats: u64,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let schema_url = match args.schema_url {
        Some(url) => url,
        None if args.allow_local_schema => format!("http://{}/openapi.yaml", args.listen),
        None => bail!(
            "pass --schema-url https://... (PIP-01 needs https), or --allow-local-schema for a local demo"
        ),
    };
    if !schema_url.starts_with("https://") {
        println!(
            "WARNING: the schema URL is not https. NON-CONFORMANT with PIP-01, local demo only."
        );
    }
    let op = Operator::start(Config {
        data_dir: args.data,
        relay_url: args.relay,
        invite: args.invite,
        schema_url,
        arbiter_fee_msat: args.arbiter_fee_sats * 1000,
        quote_ttl_secs: 3_600,
    })
    .await
    .context("could not start the operator")?;
    let info = op.info()?;
    println!("EXPERIMENTAL operator. Test federation only.");
    println!("escrow key    {}", info.escrow_pubkey);
    println!("resolver key  {}", info.resolver_pubkey);
    println!("arbiter key   {}", info.arbiter_key);
    println!("descriptor    {}", info.descriptor_coordinate);
    println!(
        "listening on  http://{}   (arbiter policy: DEMO PLACEHOLDER, not arbitration)",
        args.listen
    );
    tokio::spawn(watch(op.clone()));
    serve(op, args.listen).await
}
