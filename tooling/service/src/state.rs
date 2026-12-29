use crate::{kora, listing::RegistryListing, prover, LandedHistory, Metrics, OrcaPools};
use intents_chain::CachedRpc;
use intents_client::remote::RemoteTransport;
use intents_spec::chain::cluster::Cluster;

pub struct Service {
    pub chain: CachedRpc,
    /// Whether `x-intents-tamper: 1` changes a plan, which only the playground asks for.
    pub allow_tamper: bool,
    pub metrics: Metrics,
    /// The prover that `/v1/intents/prover` forwards to, when the service runs one.
    pub prover: Option<prover::Prover>,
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
    /// The cluster that the Vector texts name, as their builds name it.
    pub cluster: Cluster,
    /// The organizations' profiles, from the config or from their domains.
    pub profiles: crate::profiles::OrganizationProfiles,
    /// The verified-build status of builder programs, a hint that no decision reads.
    pub verified_builds: crate::verified_builds::VerifiedBuilds,
}

impl Service {
    /// A funded account that pays the fee of a simulation whose payer may hold no SOL, such as a
    /// Squads vault. A simulation checks no signature, but the runtime still charges its fee payer.
    /// The relay's fee payer must hold SOL to send any relayed transaction.
    pub(crate) fn simulation_fee_payer(&self) -> Option<intents_spec::Address> {
        self.relay.as_ref().map(kora::KoraRelay::payer)
    }
}
