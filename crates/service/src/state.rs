use crate::{kora, listing::RegistryListing, prover, LandedHistory, Metrics, OrcaPools};
use intents_chain::CachedRpc;
use intents_client::remote::RemoteTransport;
use intents_spec::cluster::Cluster;

pub struct Service {
    pub chain: CachedRpc,
    /// Whether `x-intents-tamper: 1` changes a plan, which only the playground asks for.
    pub allow_tamper: bool,
    pub metrics: Metrics,
    /// The prover that `/v1/intents/prover` forwards to, when the service runs one.
    pub prover: Option<prover::Prover>,
    /// A bunker owner's private spends, when the service reads a Privacy Rings indexer.
    #[cfg(feature = "private-bunker")]
    pub private_bunker: Option<crate::private_bunker::PrivateBunker>,
    /// The optional local Kora proof of concept. This service never holds its fee-payer key.
    pub relay: Option<kora::KoraRelay>,
    /// The wallets' rendered history entries, which never change.
    pub history: LandedHistory,
    pub vector_wallets: crate::services::vectors::VectorStore,
    /// The registry's organizations and indexes, which the start-up read lists.
    pub registry: RegistryListing,
    /// The Whirlpools of each mint pair that the Orca route listed.
    pub orca_pools: OrcaPools,
    /// Every remote recipe's call goes through it.
    pub remote: RemoteTransport,
    /// The cluster that the Vector and ring program texts name, as their builds name it.
    pub cluster: Cluster,
}

impl Service {
    /// A funded account that pays the fee of a simulation whose payer may hold no SOL, such as a
    /// Squads vault. A simulation checks no signature, but the runtime still charges its fee payer.
    /// The relay's fee payer must hold SOL to send any relayed transaction.
    pub(crate) fn simulation_fee_payer(&self) -> Option<intents_spec::Address> {
        self.relay.as_ref().map(kora::KoraRelay::payer)
    }
}
