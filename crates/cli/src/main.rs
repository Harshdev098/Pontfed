//! EXPERIMENTAL pontfed command line. Test federations only.

mod agent;
mod chain;
mod chain_view;
mod common;
mod ctx;
mod customer;
mod discovery;
mod operator_cmd;
mod smoke;
mod state;
mod util;

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};

use ctx::Global;

#[derive(Parser)]
#[command(
    version,
    about = "EXPERIMENTAL: Pontmore + Fedimint escrow demo. Test federations only."
)]
struct Cli {
    /// Directory for keys, wallets and state. Ignored by git.
    #[arg(long, global = true, default_value = ".pontfed")]
    data: PathBuf,
    /// Relay URL. Default: the one `pontfed-devnet` wrote to <data>/relay.txt.
    #[arg(long, global = true)]
    relay: Option<String>,
    /// Allow an http:// or loopback schema URL. NON-CONFORMANT with PIP-01; local demo only.
    #[arg(long, global = true)]
    allow_local_schema: bool,
    /// Override the operator base URL taken from the schema's `servers`.
    #[arg(long, global = true)]
    operator_url: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum Who {
    Agent,
    Customer,
    Operator,
}

impl Who {
    fn name(self) -> &'static str {
        match self {
            Who::Agent => "agent",
            Who::Customer => "customer",
            Who::Operator => "operator",
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// M0: create an escrow and release it with the module client alone.
    Smoke,
    /// Print an actor's Nostr public key (hex).
    Id { who: Who },
    /// Test faucet: mint ecash out of thin air (test federation only).
    Faucet {
        who: Who,
        #[arg(long, default_value_t = 100_000)]
        sats: u64,
    },
    /// Print an actor's ecash balance.
    Balance { who: Who },
    /// Operator: web service, watcher and demo arbiter.
    Operator {
        #[command(subcommand)]
        command: OperatorCmd,
    },
    Agent {
        #[command(subcommand)]
        command: AgentCmd,
    },
    Customer {
        #[command(subcommand)]
        command: CustomerCmd,
    },
    /// Fetch a coordination, validate it and show it beside the Fedimint contract.
    Chain(chain::ChainArgs),
}

#[derive(Subcommand)]
enum OperatorCmd {
    Run {
        #[arg(long, default_value = "127.0.0.1:7878")]
        listen: SocketAddr,
        /// https URL where the OpenAPI file is hosted. Default (with --allow-local-schema): served by this process.
        #[arg(long)]
        schema_url: Option<String>,
        #[arg(long, default_value_t = 500)]
        arbiter_fee_sats: u64,
    },
}

#[derive(Args)]
struct Root {
    /// Coordination id (the root event id), hex or note id.
    root: String,
}

#[derive(Args)]
struct Wait {
    /// Seconds to wait for the federation to rule.
    #[arg(long, default_value_t = 240)]
    wait_secs: u64,
}

#[derive(Subcommand)]
enum AgentCmd {
    /// PIP-00: announce pontmore/swap@1 and the operator's escrow descriptor.
    Publish,
    /// Verify everything, then post core/accept.
    Accept(Root),
    /// Create the escrow contract, register it with the operator, tell the customer.
    Fund {
        #[command(flatten)]
        root: Root,
        /// Seconds after fiat_confirm_by that the contract timeout falls.
        #[arg(long, default_value_t = 60)]
        timeout_margin_secs: u64,
    },
    /// Confirm the (simulated) fiat, authorise settlement, send the release signature.
    Confirm(Root),
    /// After fiat_pay_by with no payment: post core/authorize_refund.
    AuthorizeRefund(Root),
    /// After the contract timeout: bring in the arbiter.
    Engage(Root),
    /// Claim this wallet's claim-pool entry after a ruling.
    Claim {
        #[command(flatten)]
        root: Root,
        #[command(flatten)]
        wait: Wait,
    },
    /// Silent arbiter: trigger the Refund fallback and claim.
    Fallback(Root),
}

#[derive(Subcommand)]
enum CustomerCmd {
    /// Discover the agent's escrow service and get a signed quote.
    Quote {
        /// The agent's public key (hex or npub); see `pontfed id agent`.
        #[arg(long)]
        agent: String,
        #[arg(long, default_value_t = 60_000)]
        sats: u64,
    },
    /// Post the coordination root (swap proposal).
    Propose {
        #[arg(long, default_value_t = 180)]
        accept_secs: u64,
        #[arg(long, default_value_t = 300)]
        pay_secs: u64,
        #[arg(long, default_value_t = 480)]
        confirm_secs: u64,
        #[arg(long, default_value = "1000")]
        fiat: String,
        #[arg(long, default_value = "KES")]
        currency: String,
    },
    /// Check the contract, then post swap/fiat_sent (fiat is simulated).
    Pay(Root),
    /// Take the release signature and redeem the ecash.
    Redeem(Root),
    /// After fiat_confirm_by with no confirmation: open a dispute and engage the arbiter.
    Dispute(Root),
    /// Claim this wallet's claim-pool entry after a ruling.
    Claim {
        #[command(flatten)]
        root: Root,
        #[command(flatten)]
        wait: Wait,
    },
    /// Silent arbiter: trigger the Refund fallback and claim.
    Fallback(Root),
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let g = Global {
        data: cli.data.clone(),
        relay: cli.relay,
        allow_local_schema: cli.allow_local_schema,
        operator_url: cli.operator_url,
    };
    match cli.command {
        Command::Smoke => smoke::run(&cli.data).await,
        Command::Id { who } => {
            let keys = nostr_io::keys::load_or_create(&g.data.join(who.name()).join("nostr.key"))?;
            println!("{}", keys.public_key().to_hex());
            Ok(())
        }
        Command::Faucet { who, sats } => {
            let wallet = escrow_adapter::Wallet::open(
                &g.data.join(who.name()).join("fedimint"),
                &g.invite()?,
            )
            .await?;
            wallet.wait_for_federation_time().await?;
            wallet.faucet(sats).await?;
            println!(
                "{}: balance {}",
                who.name(),
                util::sats(wallet.balance_msat().await?)
            );
            wallet.shutdown().await;
            Ok(())
        }
        Command::Balance { who } => {
            let wallet = escrow_adapter::Wallet::open(
                &g.data.join(who.name()).join("fedimint"),
                &g.invite()?,
            )
            .await?;
            println!(
                "{}: balance {}",
                who.name(),
                util::sats(wallet.balance_msat().await?)
            );
            wallet.shutdown().await;
            Ok(())
        }
        Command::Operator {
            command:
                OperatorCmd::Run {
                    listen,
                    schema_url,
                    arbiter_fee_sats,
                },
        } => operator_cmd::run(&g, listen, schema_url, arbiter_fee_sats).await,
        Command::Agent { command } => match command {
            AgentCmd::Publish => agent::publish(&g).await,
            AgentCmd::Accept(r) => agent::accept(&g, &r.root).await,
            AgentCmd::Fund {
                root,
                timeout_margin_secs,
            } => agent::fund(&g, &root.root, timeout_margin_secs).await,
            AgentCmd::Confirm(r) => agent::confirm(&g, &r.root).await,
            AgentCmd::AuthorizeRefund(r) => agent::authorize_refund(&g, &r.root).await,
            AgentCmd::Engage(r) => agent::engage(&g, &r.root).await,
            AgentCmd::Claim { root, wait } => {
                agent::claim_cmd(&g, &root.root, wait.wait_secs).await
            }
            AgentCmd::Fallback(r) => agent::fallback(&g, &r.root).await,
        },
        Command::Customer { command } => match command {
            CustomerCmd::Quote { agent, sats } => customer::quote(&g, &agent, sats).await,
            CustomerCmd::Propose {
                accept_secs,
                pay_secs,
                confirm_secs,
                fiat,
                currency,
            } => {
                let dl = customer::Deadlines3 {
                    accept_secs,
                    pay_secs,
                    confirm_secs,
                };
                customer::propose(&g, dl, &fiat, &currency).await
            }
            CustomerCmd::Pay(r) => customer::pay(&g, &r.root).await,
            CustomerCmd::Redeem(r) => customer::redeem(&g, &r.root).await,
            CustomerCmd::Dispute(r) => customer::dispute(&g, &r.root).await,
            CustomerCmd::Claim { root, wait } => {
                customer::claim_cmd(&g, &root.root, wait.wait_secs).await
            }
            CustomerCmd::Fallback(r) => customer::fallback(&g, &r.root).await,
        },
        Command::Chain(args) => chain::run(&g, args).await,
    }
}
