use crate::{kora, listing::RegistryListing, prover, BunkerVaults, LandedHistory, Metrics, OrcaPools};
use sdp_intents_chain::CachedRpc;
use sdp_intents_client::remote::RemoteTransport;

pub struct Service {
    pub chain: CachedRpc,
    /// Whether `x-sdp-tamper: 1` changes a plan, which only the playground asks for.
    pub allow_tamper: bool,
    pub metrics: Metrics,
    /// The prover that `/v1/intents/prover` forwards to, when the service runs one.
    pub prover: Option<prover::Prover>,
    /// A bunker owner's private spends, when the service reads a Privacy Rings indexer.
    #[cfg(feature = "private-bunker")]
    pub private_bunker: Option<crate::private_bunker::PrivateBunker>,
    /// The optional local Kora proof of concept. This service never holds its fee-payer key.
    pub bunker_relay: Option<kora::KoraRelay>,
    /// The wallets' rendered history entries, which never change.
    pub history: LandedHistory,
    pub bunker_vaults: BunkerVaults,
    /// The registry's organizations and indexes, which the start-up read lists.
    pub registry: RegistryListing,
    /// The Whirlpools of each mint pair that the Orca route listed.
    pub orca_pools: OrcaPools,
    /// Every remote recipe's call goes through it.
    pub remote: RemoteTransport,
    /// The cluster that the bunker program's and the ring program's texts name, as their builds name it.
    pub cluster: String,
}
