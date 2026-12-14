//! EXPERIMENTAL pontfed command line. Test federations only.

mod smoke;
mod util;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "EXPERIMENTAL: Pontmore + Fedimint escrow demo. Test federations only.")]
struct Cli {
    /// Directory for keys, wallets and state. Ignored by git.
    #[arg(long, global = true, default_value = ".pontfed")]
    data: std::path::PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// M0: create an escrow and release it with the module client alone.
    Smoke,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Smoke => smoke::run(&cli.data).await,
    }
}
