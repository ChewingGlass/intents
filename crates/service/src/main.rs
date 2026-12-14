//! `sdp-intents-service --rpc <url>`: serves the API on `--listen`. Without `--rpc` or `INTENTS_RPC`,
//! it reads `RPC_URL` and `RPC_KEY` as `sdp_intents_client::rpc_key` says.

use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches, Parser};

use sdp_intents_chain::{CacheLimits, CachedRpc, ChainConfig, SimulateIn};
use sdp_intents_client::remote::{EndpointPolicy, RemoteTransport};
#[cfg(feature = "private-bunker")]
use sdp_intents_service::private_bunker::PrivateBunker;
use sdp_intents_service::{router, Metrics, RegistryListing, Service};
use sdp_intents_spec::cluster::Cluster;

#[derive(Parser)]
#[command(name = "sdp-intents-service", about = "The SDP intents planner behind an HTTP API")]
struct Args {
    /// The RPC. An RPC URL can hold an API key, so a container passes it in the environment. Without
    /// this flag and `INTENTS_RPC`, the service reads `RPC_URL`.
    #[arg(
        long,
        env = "INTENTS_RPC",
        default_value = "http://127.0.0.1:8899",
        hide_env_values = true,
        value_parser = keyed_rpc
    )]
    rpc: String,

    /// The websocket of the RPC. The default is the RPC's host at the next port, as a validator
    /// serves it.
    #[arg(long, env = "INTENTS_WS", hide_env_values = true)]
    ws: Option<String>,

    #[arg(long, default_value = "127.0.0.1:8787")]
    listen: SocketAddr,

    /// How long the cache serves an account that no subscription covers.
    #[arg(long, default_value_t = 400)]
    max_age_ms: u64,

    /// Simulates with `simulateTransaction` on the RPC, in place of LiteSVM in this process.
    #[arg(long)]
    simulate_on_rpc: bool,

    /// Honors `x-sdp-tamper: 1`, which the playground uses to show `begin_intent` refusing a plan.
    #[arg(long)]
    allow_tamper: bool,

    /// Enables the local Kora relay of Vector wallets.
    #[arg(long)]
    kora: Option<String>,

    /// Lets a service with `--kora` listen on an address other than loopback, such as a
    /// container's. Without it the relay refuses to start there. Any caller can then have Kora's fee
    /// payer sign a Vector relay transaction, so it is for a prototype only.
    #[arg(long, requires = "kora")]
    kora_unsafe_public: bool,

    /// The exact local relay quote in base units.
    #[arg(long, default_value = "5000")]
    relay_fee: NonZeroU64,

    /// Fee asset: the system-program address for SOL, otherwise an SPL token mint.
    #[arg(long, default_value = "11111111111111111111111111111111")]
    relay_mint: String,

    /// A Privacy Rings prover, which `/v1/intents/prover` forwards to for a caller that does not
    /// prove in its own host.
    #[arg(long)]
    prover: Option<String>,

    /// A Privacy Rings indexer. With it and `--prover`, the service builds a bunker owner's private
    /// spends (`/v1/bunker/private/*`).
    #[arg(long)]
    ring_indexer: Option<String>,

    /// The pool tree that new notes go into. The default is the tree of the Privacy Rings localnet
    /// snapshot.
    #[arg(long, default_value = "777pvSGe5LaBd9nCczvE2FXEauiwtfGJ5XRpjKyniGor")]
    ring_tree: String,

    /// The cluster that the Vector and ring program texts name, as their builds name it.
    #[arg(long, default_value = "mainnet", value_parser = cluster_flag)]
    cluster: Cluster,

    /// Allow public HTTPS endpoints by default. Local mode also allows loopback origins set in
    /// SDP_INTENTS_PROVIDER_ORIGINS.
    #[arg(long, value_parser = endpoint_policy)]
    endpoints: Option<EndpointPolicy>,
}

fn keyed_rpc(text: &str) -> Result<String, String> {
    Ok(sdp_intents_client::rpc_key::with_env_key(text))
}

/// The arguments, with `RPC_URL` in place of the default RPC when neither `--rpc` nor `INTENTS_RPC`
/// is set.
fn arguments() -> Result<Args, clap::Error> {
    let matches = Args::command().get_matches();
    let mut args = Args::from_arg_matches(&matches)?;
    if matches.value_source("rpc") == Some(ValueSource::DefaultValue) {
        if let Some(url) = std::env::var("RPC_URL").ok().filter(|url| !url.is_empty()) {
            args.rpc = sdp_intents_client::rpc_key::with_env_key(&url);
        }
    }

    Ok(args)
}

fn cluster_flag(text: &str) -> Result<Cluster, String> {
    Cluster::from_name(text).ok_or_else(|| "`localnet`, `devnet` or `mainnet`".to_owned())
}

fn endpoint_policy(text: &str) -> Result<EndpointPolicy, String> {
    match text {
        "public" => Ok(EndpointPolicy::Public),
        "local" => Ok(EndpointPolicy::Local),
        _ => Err("`public` or `local`".to_owned()),
    }
}

/// A build without the `private-bunker` feature refuses `--ring-indexer`, so a playground that runs
/// such a build stops at start, not at its first private spend.
#[cfg(not(feature = "private-bunker"))]
fn refuse_private_bunker(args: &Args) -> Result<(), String> {
    match args.ring_indexer {
        Some(_) => Err("`--ring-indexer` needs the service built with `--features private-bunker`".to_owned()),
        None => Ok(()),
    }
}

#[cfg(feature = "private-bunker")]
fn private_bunker(args: &Args) -> Result<Option<PrivateBunker>, String> {
    let (Some(indexer), Some(prover)) = (&args.ring_indexer, &args.prover) else { return Ok(None) };
    if !args.listen.ip().is_loopback() {
        return Err("the private Bunker test routes require a loopback listener".to_owned());
    }

    let tree = args.ring_tree.parse().map_err(|_| format!("`{}` is not an address", args.ring_tree))?;

    Ok(Some(PrivateBunker::new(
        args.rpc.clone(),
        indexer.clone(),
        prover.clone(),
        tree,
        args.cluster.name().to_owned(),
    )))
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match arguments() {
        Ok(args) => args,
        Err(error) => error.exit(),
    };

    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn relay(args: &Args) -> Result<Option<sdp_intents_service::kora::KoraRelay>, String> {
    let Some(endpoint) = &args.kora else { return Ok(None) };

    if !args.listen.ip().is_loopback() && !args.kora_unsafe_public {
        return Err("the relay listens on loopback unless --kora-unsafe-public is set".to_owned());
    }

    let mint = sdp_intents_client::json::from_base58(&args.relay_mint).ok_or("the relay mint is not an address")?;
    let relay = sdp_intents_service::kora::KoraRelay::connect(
        endpoint,
        std::env::var("INTENTS_KORA_API_KEY").ok(),
        mint,
        args.relay_fee,
    )
    .await
    .map_err(|error| error.message)?;

    Ok(Some(relay))
}

async fn run(args: Args) -> Result<(), String> {
    #[cfg(not(feature = "private-bunker"))]
    refuse_private_bunker(&args)?;

    let ws = args.ws.clone().map_or_else(|| websocket_url(&args.rpc), Ok)?;
    let simulate_in = if args.simulate_on_rpc { SimulateIn::Rpc } else { SimulateIn::Process };
    let config =
        ChainConfig { max_age: Duration::from_millis(args.max_age_ms), simulate_in, limits: CacheLimits::DEFAULT };
    let followed = CachedRpc::connect(&args.rpc, &ws, config);
    let relay = relay(&args).await?;
    let endpoints = args.endpoints.unwrap_or(EndpointPolicy::Public);
    let service = Service {
        chain: followed.chain,
        allow_tamper: args.allow_tamper,
        metrics: Metrics::default(),
        prover: args.prover.as_deref().map(sdp_intents_service::prover::Prover::new).transpose()?,
        #[cfg(feature = "private-bunker")]
        private_bunker: private_bunker(&args)?,
        relay,
        history: sdp_intents_service::LandedHistory::default(),
        vector_wallets: Default::default(),
        registry: RegistryListing::default(),
        orca_pools: sdp_intents_service::OrcaPools::default(),
        remote: RemoteTransport::new(endpoints).map_err(|error| error.to_string())?,
        cluster: args.cluster,
    };

    let service = Arc::new(service);
    let starting = Arc::clone(&service);
    let follower = followed.follower;
    tokio::spawn(async move {
        sdp_intents_service::warm::keep_warm(follower, starting.chain.clone(), &starting.registry).await;
    });

    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .map_err(|error| format!("cannot listen on {}: {error}", args.listen))?;
    eprintln!(
        "sdp-intents-service on http://{} over {} and {}, simulating in {}, with {} endpoints",
        args.listen,
        host_of(&args.rpc),
        host_of(&ws),
        simulate_in.name(),
        endpoints.name(),
    );

    axum::serve(listener, router(service))
        .with_graceful_shutdown(stop_signal())
        .await
        .map_err(|error| error.to_string())
}

/// Ctrl-C, or the SIGTERM that a container runtime such as Cloud Run sends before it kills the
/// process.
async fn stop_signal() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut terminate) => terminate.recv().await,
            Err(_) => std::future::pending().await,
        }
    };

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate => {}
    }
}

/// The scheme and host of a URL, without the path and query that can hold an API key.
fn host_of(url: &str) -> &str {
    let host_end = url.find("://").map_or(0, |scheme| scheme.saturating_add(3));
    let rest = url.get(host_end..).unwrap_or_default();
    let end = rest.find(['/', '?']).map_or(url.len(), |at| host_end.saturating_add(at));

    url.get(..end).unwrap_or(url)
}

/// `http://host:8899` becomes `ws://host:8900`, and `https` becomes `wss`.
fn websocket_url(rpc: &str) -> Result<String, String> {
    let (scheme, rest) = rpc.split_once("://").ok_or_else(|| format!("`{rpc}` is not a URL"))?;
    let scheme = if scheme == "https" { "wss" } else { "ws" };
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(host, path)| (host, path));

    let host = match host.rsplit_once(':') {
        Some((name, port)) => {
            let port: u16 = port.parse().map_err(|_| format!("`{rpc}` has no valid port"))?;
            format!("{name}:{}", port.checked_add(1).ok_or_else(|| format!("`{rpc}` has the last port"))?)
        }
        None => host.to_owned(),
    };

    Ok(format!("{scheme}://{host}/{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unsafe_public_flag_needs_the_relay() {
        assert!(Args::try_parse_from(["sdp-intents-service", "--kora-unsafe-public"]).is_err());
        assert!(Args::try_parse_from(["sdp-intents-service", "--kora", "http://127.0.0.1:18093"]).is_ok());
    }

    #[test]
    fn the_websocket_is_at_the_next_port() {
        assert_eq!(websocket_url("http://127.0.0.1:8899").unwrap(), "ws://127.0.0.1:8900/");
        assert_eq!(websocket_url("https://rpc.example.com/key").unwrap(), "wss://rpc.example.com/key");
    }

    #[test]
    fn the_start_up_line_names_only_the_host() {
        assert_eq!(host_of("https://devnet.helius-rpc.com/?api-key=secret"), "https://devnet.helius-rpc.com");
        assert_eq!(host_of("wss://rpc.example.com/key"), "wss://rpc.example.com");
        assert_eq!(host_of("http://127.0.0.1:8899"), "http://127.0.0.1:8899");
    }
}
