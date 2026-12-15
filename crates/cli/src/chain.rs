//! `pontfed chain`: fetch, validate and print a coordination.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;
use escrow_adapter::Reader;
use nostr_io::relay::Relay;
use pontmore_core::chain::{Bundle, Report};

use crate::chain_view;
use crate::common::secured_escrow;
use crate::ctx::{Global, parse_root};
use crate::util::now;

#[derive(Args)]
pub struct ChainArgs {
    /// Coordination id. Not needed with --file.
    root: Option<String>,
    /// Replay a saved chain (JSON bundle) instead of asking the relay.
    #[arg(long)]
    file: Option<PathBuf>,
    /// Save the fetched chain as a JSON bundle.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Keep polling until the chain reaches this state (e.g. settled, refunded).
    #[arg(long)]
    wait: Option<String>,
    #[arg(long, default_value_t = 120)]
    timeout: u64,
}

pub async fn run(g: &Global, args: ChainArgs) -> Result<()> {
    if let Some(file) = &args.file {
        let bundle: Bundle =
            serde_json::from_str(&std::fs::read_to_string(file)?).context("not a chain bundle")?;
        let report = bundle.validate()?;
        chain_view::print(&bundle, &report, None, "(no federation: replaying a file)");
        return Ok(());
    }
    let root = parse_root(
        args.root
            .as_deref()
            .context("give a coordination id or --file")?,
    )?;
    let relay = Relay::connect(&g.relay_url()?).await?;
    let deadline = now() + args.timeout;
    let (bundle, report) = loop {
        let bundle = relay.chain(root).await?;
        let report = bundle.validate()?;
        match &args.wait {
            Some(want)
                if report.state.phase.as_str() != want
                    && !report.state.is_terminal()
                    && now() < deadline =>
            {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            _ => break (bundle, report),
        }
    };
    if let Some(path) = &args.save {
        std::fs::write(path, serde_json::to_string_pretty(&bundle)?)?;
    }
    show(g, &bundle, &report).await;
    if let Some(want) = &args.wait
        && report.state.phase.as_str() != want
    {
        bail!("the chain is {}, not {want}", report.state.label());
    }
    Ok(())
}

async fn show(g: &Global, bundle: &Bundle, report: &Report) {
    let contract = match (secured_escrow(report), g.invite()) {
        (Some((_, escrow_id)), Ok(invite)) => match Reader::connect(&invite).await {
            Ok(reader) => reader.contract(&escrow_id).await.ok().flatten(),
            Err(_) => None,
        },
        _ => None,
    };
    chain_view::print(bundle, report, contract.as_ref(), "no contract yet");
}
