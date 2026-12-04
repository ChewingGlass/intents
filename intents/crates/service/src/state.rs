use crate::{
    kora, listing::RegistryListing, private_bunker, prover, BunkerOwners, FoundWitnesses, LandedHistory, Metrics,
};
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
    pub private_bunker: Option<private_bunker::PrivateBunker>,
    /// The optional local Kora proof of concept. This service never holds its fee-payer key.
    pub bunker_relay: Option<kora::KoraRelay>,
    pub found_witnesses: FoundWitnesses,
    /// The wallets' rendered history entries, which never change.
    pub history: LandedHistory,
    pub bunker_owners: BunkerOwners,
    /// The registry's organizations and indexes, which the start-up read lists.
    pub registry: RegistryListing,
    /// Every remote recipe's call goes through it.
    pub remote: RemoteTransport,
    /// The cluster that the bunker program's and the ring program's texts name, as their builds name it.
    pub cluster: String,
}
