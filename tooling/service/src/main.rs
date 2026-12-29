//! `intents-service --rpc <url>`: serves the API on `--listen`. Without `--rpc` or `INTENTS_RPC`,
//! it reads `RPC_URL` and `RPC_KEY` as `intents_client::rpc_key` says.

use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches, Parser};

use intents_chain::{CacheLimits, CachedRpc, ChainConfig, SimulateIn};
use intents_client::remote::{EndpointPolicy, RemoteTransport};
use intents_service::verified_builds::VerifiedBuilds;
use intents_service::{router, Metrics, RegistryListing, Service};
use intents_spec::chain::cluster::Cluster;

#[derive(Parser)]
#[command(name = "intents-service", about = "The intents planner behind an HTTP API")]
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

    /// Honors `x-intents-tamper: 1`, which the playground uses to show `execute` refusing a
    /// plan.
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

    /// The relay's price for each signature of a message, in base units.
    #[arg(long, default_value = "5000")]
    relay_fee: NonZeroU64,

    /// Fee asset: the system-program address for SOL, otherwise an SPL token mint.
    #[arg(long, default_value = "11111111111111111111111111111111")]
    relay_mint: String,

    /// A Privacy Rings prover, which `/v1/intents/prover` forwards to for a caller that does not
    /// prove in its own host.
    #[arg(long)]
    prover: Option<String>,

    /// The cluster that the Vector texts name, as their builds name it.
    #[arg(long, default_value = "mainnet", value_parser = cluster_flag)]
    cluster: Cluster,

    /// Allow public HTTPS endpoints by default. Local mode also allows loopback origins set in
    /// INTENTS_PROVIDER_ORIGINS.
    #[arg(long, value_parser = endpoint_policy)]
    endpoints: Option<EndpointPolicy>,

    /// A JSON file of organization profiles, `{ "<organization>": { "name", ... } }`, which the
    /// service states in place of fetching each organization's own file.
    #[arg(long)]
    organization_profiles: Option<std::path::PathBuf>,

    /// The verified-builds API that reports whether a builder program has a verified build, or
    /// `off`. The default is OtterSec's service of the cluster, and none on localnet.
    #[arg(long)]
    verified_builds_api: Option<String>,
}

fn keyed_rpc(text: &str) -> Result<String, String> {
    Ok(intents_client::rpc_key::with_env_key(text))
}

/// The arguments, with `RPC_URL` in place of the default RPC when neither `--rpc` nor `INTENTS_RPC`
/// is set.
fn arguments() -> Result<Args, clap::Error> {
    let matches = Args::command().get_matches();
    let mut args = Args::from_arg_matches(&matches)?;
    if matches.value_source("rpc") == Some(ValueSource::DefaultValue) {
        if let Some(url) = std::env::var("RPC_URL").ok().filter(|url| !url.is_empty()) {
            args.rpc = intents_client::rpc_key::with_env_key(&url);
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

async fn relay(args: &Args) -> Result<Option<intents_service::kora::KoraRelay>, String> {
    let Some(endpoint) = &args.kora else { return Ok(None) };

    if !args.listen.ip().is_loopback() && !args.kora_unsafe_public {
        return Err("the relay listens on loopback unless --kora-unsafe-public is set".to_owned());
    }

    let mint = intents_client::json::from_base58(&args.relay_mint).ok_or("the relay mint is not an address")?;
    let relay = intents_service::kora::KoraRelay::connect(
        endpoint,
        std::env::var("INTENTS_KORA_API_KEY").ok(),
        mint,
        args.relay_fee,
    )
    .await
    .map_err(|error| error.message)?;

    Ok(Some(relay))
}

/// The profiles that the file at `path` states, and a fetch of every other organization's file.
fn profiles(path: Option<&std::path::Path>) -> Result<intents_service::profiles::OrganizationProfiles, String> {
    let stated = match path {
        None => Default::default(),
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?
        }
    };

    intents_service::profiles::OrganizationProfiles::new(stated, true)
}

fn verified_builds(api: Option<&str>, cluster: Cluster) -> Result<VerifiedBuilds, String> {
    match api.or(intents_service::verified_builds::default_base(cluster)) {
        None | Some("off") => Ok(VerifiedBuilds::off()),
        Some(base) => VerifiedBuilds::at(base),
    }
}

async fn run(args: Args) -> Result<(), String> {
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
        prover: args.prover.as_deref().map(intents_service::prover::Prover::new).transpose()?,
        relay,
        history: intents_service::LandedHistory::default(),
        vector_wallets: Default::default(),
        registry: RegistryListing::default(),
        orca_pools: intents_service::OrcaPools::default(),
        remote: RemoteTransport::new(endpoints).map_err(|error| error.to_string())?,
        cluster: args.cluster,
        profiles: profiles(args.organization_profiles.as_deref())?,
        verified_builds: verified_builds(args.verified_builds_api.as_deref(), args.cluster)?,
    };

    let service = Arc::new(service);
    let starting = Arc::clone(&service);
    let follower = followed.follower;
    tokio::spawn(async move {
        intents_service::warm::keep_warm(follower, starting.chain.clone(), &starting.registry).await;
    });

    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .map_err(|error| format!("cannot listen on {}: {error}", args.listen))?;
    eprintln!(
        "intents-service on http://{} over {} and {}, simulating in {}, with {} endpoints",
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
        assert!(Args::try_parse_from(["intents-service", "--kora-unsafe-public"]).is_err());
        assert!(Args::try_parse_from(["intents-service", "--kora", "http://127.0.0.1:18093"]).is_ok());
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
