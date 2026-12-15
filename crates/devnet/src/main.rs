//! EXPERIMENTAL local test network: four real Fedimint guardians in one
//! process (mint + escrow + dummy faucet, in-memory) and a Nostr relay.
//! Test use only. Nothing here touches real money or a real network.
//!
//! The guardian launch code follows `fedimint-testing` (MIT), minus its
//! gateway, bitcoind and RocksDB dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use fedimint_connectors::ConnectorRegistry;
use fedimint_core::config::FederationId;
use fedimint_core::core::ModuleKind;
use fedimint_core::db::Database;
use fedimint_core::db::mem_impl::MemDatabase;
use fedimint_core::envs::BitcoinRpcConfig;
use fedimint_core::invite_code::InviteCode;
use fedimint_core::module::ApiAuth;
use fedimint_core::net::IP2PConnections;
use fedimint_core::rustls::install_crypto_provider;
use fedimint_core::setup_code::{PeerEndpoints, PeerSetupCode};
use fedimint_core::task::TaskGroup;
use fedimint_core::util::SafeUrl;
use fedimint_core::{ChainId, Feerate, PeerId};
use fedimint_server::config::{ConfigGenParams, ServerConfig};
use fedimint_server::core::ServerModuleInitRegistry;
use fedimint_server::net::api::ApiSecrets;
use fedimint_server::net::p2p::{ReconnectP2PConnections, p2p_status_channels};
use fedimint_server::net::p2p_connector::{IP2PConnector, TlsTcpConnector, gen_cert_and_key};
use fedimint_server::{ConnectionLimits, consensus};
use fedimint_server_core::bitcoin_rpc::{DynServerBitcoinRpc, IServerBitcoinRpc};
use nostr_relay_builder::{LocalRelay, RelayBuilder};
use tokio_rustls::rustls;

const PEERS: u16 = 4;

#[derive(Parser)]
#[command(about = "EXPERIMENTAL: local Fedimint test federation and Nostr relay")]
struct Args {
    /// Where invite.txt and relay.txt are written for the other commands.
    #[arg(long, default_value = ".pontfed")]
    data: PathBuf,
    /// Guardians use base_port .. base_port + 12.
    #[arg(long, default_value_t = 18000)]
    base_port: u16,
    #[arg(long, default_value_t = 17777)]
    relay_port: u16,
}

/// The guardians never talk to bitcoin: the wallet module is not loaded. This
/// only satisfies the interface.
#[derive(Debug)]
struct NoBitcoin;

#[async_trait::async_trait]
impl IServerBitcoinRpc for NoBitcoin {
    fn get_bitcoin_rpc_config(&self) -> BitcoinRpcConfig {
        BitcoinRpcConfig {
            kind: "none".into(),
            url: self.get_url(),
        }
    }
    fn get_url(&self) -> SafeUrl {
        "http://no-bitcoin.invalid".parse().expect("static url")
    }
    async fn get_block_count(&self) -> Result<u64> {
        Ok(0)
    }
    async fn get_block_hash(&self, _: u64) -> Result<fedimint_core::bitcoin::BlockHash> {
        anyhow::bail!("no bitcoin in the local test federation")
    }
    async fn get_block(
        &self,
        _: &fedimint_core::bitcoin::BlockHash,
    ) -> Result<fedimint_core::bitcoin::Block> {
        anyhow::bail!("no bitcoin in the local test federation")
    }
    async fn get_feerate(&self) -> Result<Option<Feerate>> {
        Ok(None)
    }
    async fn submit_transaction(&self, _: fedimint_core::bitcoin::Transaction) -> Result<()> {
        Ok(())
    }
    async fn get_sync_progress(&self) -> Result<Option<f64>> {
        Ok(None)
    }
    async fn get_chain_id(&self) -> Result<ChainId> {
        // an unknown hash is read as a private regtest network
        use fedimint_core::bitcoin::BlockHash;
        use fedimint_core::bitcoin::hashes::Hash;
        Ok(ChainId::new(BlockHash::from_byte_array([0x11; 32])))
    }
}

fn config_gen_params(
    peers: &[PeerId],
    base_port: u16,
    registry: &ServerModuleInitRegistry,
) -> Result<BTreeMap<PeerId, ConfigGenParams>> {
    let enabled_modules: BTreeSet<ModuleKind> = registry.iter().map(|(k, _)| k.clone()).collect();
    let tls: BTreeMap<_, _> = peers
        .iter()
        .map(|p| Ok((*p, gen_cert_and_key(&format!("peer-{}", p.to_usize()))?)))
        .collect::<Result<_>>()?;
    let setup: BTreeMap<PeerId, PeerSetupCode> = peers
        .iter()
        .map(|peer| {
            let port = base_port + u16::from(*peer) * 3;
            let code = PeerSetupCode {
                name: format!("peer-{}", peer.to_usize()),
                endpoints: PeerEndpoints::Tcp {
                    api_url: format!("ws://127.0.0.1:{}", port + 1).parse().expect("url"),
                    p2p_url: format!("fedimint://127.0.0.1:{port}").parse().expect("url"),
                    cert: tls[peer].0.as_ref().to_vec(),
                },
                // real mint fees, so the demo shows what ecash really costs
                disable_base_fees: Some(false),
                enabled_modules: None,
                federation_size: None,
                network: fedimint_core::bitcoin::Network::Regtest,
                fedimint_version: fedimint_core::version::DkgVersion::parse(
                    fedimint_core::version::cargo_pkg_release(),
                )
                .expect("valid version"),
            };
            (*peer, code)
        })
        .collect();
    Ok(peers
        .iter()
        .map(|peer| {
            let params = ConfigGenParams {
                identity: *peer,
                tls_key: Some(tls[peer].1.clone()),
                iroh_api_sk: None,
                iroh_p2p_sk: None,
                peers: setup.clone(),
                meta: BTreeMap::new(),
                disable_base_fees: false,
                enabled_modules: enabled_modules.clone(),
                network: fedimint_core::bitcoin::Network::Regtest,
            };
            (*peer, params)
        })
        .collect())
}

async fn start_guardians(base_port: u16) -> Result<(TaskGroup, InviteCode, FederationId)> {
    install_crypto_provider().await;
    let mut registry = ServerModuleInitRegistry::new();
    registry.attach(fedimint_mint_server::MintInit);
    registry.attach(fedimint_dummy_server::DummyInit);
    registry.attach(fedimint_escrow_server::EscrowInit);
    let peers: Vec<PeerId> = (0..PEERS).map(PeerId::from).collect();
    let params = config_gen_params(&peers, base_port, &registry)?;
    let configs = ServerConfig::trusted_dealer_gen(&params, &registry, "");

    let tasks = TaskGroup::new();
    for (peer, cfg) in configs.clone() {
        let port = base_port + u16::from(peer) * 3;
        let p2p_bind = format!("127.0.0.1:{port}").parse()?;
        let api_bind = format!("127.0.0.1:{}", port + 1).parse()?;
        let ui_bind = format!("127.0.0.1:{}", port + 2).parse()?;
        let decoders = registry.available_decoders(cfg.consensus.iter_module_instances());
        let db = Database::new(MemDatabase::new(), decoders);
        let registry = registry.clone();
        let subgroup = tasks.make_subgroup();
        let checkpoints = std::env::temp_dir().join(format!("pontfed-guardian-{port}"));
        std::fs::create_dir_all(&checkpoints)?;

        let connector = TlsTcpConnector::new(
            cfg.tls_config(),
            p2p_bind,
            cfg.local.p2p_endpoints.clone(),
            cfg.local.identity,
        )
        .await
        .into_dyn();
        let (status_tx, status_rx) = p2p_status_channels(connector.peers());
        let connections =
            ReconnectP2PConnections::new(cfg.local.identity, connector, &tasks, status_tx, None)
                .into_dyn();
        let bitcoin: DynServerBitcoinRpc = Arc::new(NoBitcoin);

        tasks.spawn("guardian", move |_| async move {
            let auth = || Some(ApiAuth::new("pass".to_string()));
            Box::pin(consensus::run(
                ConnectorRegistry::build_from_client_env().bind().await,
                auth(),
                auth(),
                connections,
                status_rx,
                api_bind,
                None,
                vec![],
                cfg,
                db,
                registry,
                &subgroup,
                ApiSecrets::default(),
                checkpoints,
                env!("CARGO_PKG_VERSION").to_string(),
                String::new(),
                bitcoin,
                ui_bind,
                Box::new(|_| axum::Router::new()),
                1,
                Duration::from_secs(3600),
                ConnectionLimits {
                    max_connections: 1000,
                    max_requests_per_connection: 100,
                },
                None,
            ))
            .await
            .expect("guardian stopped");
        });
    }

    let cfg0 = &configs[&PeerId::from(0)];
    let invite = InviteCode::new(
        cfg0.consensus.api_endpoints()[&PeerId::from(0)].url.clone(),
        PeerId::from(0),
        cfg0.calculate_federation_id(),
        None,
    );
    Ok((tasks, invite, cfg0.calculate_federation_id()))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let args = Args::parse();
    std::fs::create_dir_all(&args.data)?;
    for file in ["invite.txt", "relay.txt"] {
        let _ = std::fs::remove_file(args.data.join(file));
    }

    let relay = LocalRelay::new(
        RelayBuilder::default()
            .addr(IpAddr::V4(Ipv4Addr::LOCALHOST))
            .port(args.relay_port),
    );
    relay.run().await.context("start relay")?;
    let relay_url = relay.url().await.to_string();

    let (_tasks, invite, federation_id) = start_guardians(args.base_port).await?;
    // wait until a guardian answers, then until the first time votes are in
    let connectors = ConnectorRegistry::build_from_client_env().bind().await;
    let _ = rustls::crypto::CryptoProvider::get_default();
    fedimint_api_client::download_from_invite_code(&connectors, &invite)
        .await
        .context("federation did not come up")?;

    std::fs::write(args.data.join("invite.txt"), invite.to_string())?;
    std::fs::write(args.data.join("relay.txt"), &relay_url)?;
    println!("EXPERIMENTAL local test network is up. No real money.");
    println!("federation id: {federation_id}");
    println!("invite code:   {invite}");
    println!("relay:         {relay_url}");
    println!(
        "written to {}/invite.txt and relay.txt",
        args.data.display()
    );
    tokio::signal::ctrl_c().await?;
    Ok(())
}
