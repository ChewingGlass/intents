use std::sync::Arc;
use std::time::{Duration, Instant};

use solana_account_decoder_client_types::{UiAccountEncoding, UiDataSliceConfig};
use solana_commitment_config::CommitmentConfig;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client_api::config::{RpcAccountInfoConfig, RpcProgramAccountsConfig};
use solana_rpc_client_api::filter::{Memcmp, RpcFilterType};
use solana_signature::Signature;
use solana_transaction::versioned::VersionedTransaction;

use intents_client::rpc;
use intents_planner::{Simulation, SimulationResult, SlotTime};
use intents_spec::Address;

use crate::cache::State;
use crate::calls::{Metered, RpcMethod};
use crate::subscriptions::Commands;

use crate::simulator;
use crate::{
    BytesAt, CacheLimits, CachedBlockhash, CachedRpc, CachedSlotTime, ChainConfig, ChainError, FollowedRpc, Follower,
    Inner, RecentBlockhash, RpcCalls, SimulateIn, BLOCKHASH_MAX_AGE,
};

/// A performance sample covers about one minute.
const SLOT_TIME_SAMPLES: usize = 10;
const SLOT_TIME_MAX_AGE: Duration = Duration::from_secs(600);

impl CachedRpc {
    /// Reads at `processed`. `ws_url` serves the subscriptions. The cache has no follower.
    pub fn new(rpc_url: &str, ws_url: &str, max_age: Duration, simulate_in: SimulateIn) -> Self {
        let rpc = RpcClient::new_with_commitment(rpc_url.to_owned(), CommitmentConfig::processed());

        Self::with_client(rpc, ws_url, max_age, simulate_in)
    }

    /// A cache with no follower.
    pub fn with_client(rpc: RpcClient, ws_url: &str, max_age: Duration, simulate_in: SimulateIn) -> Self {
        Self::build(rpc, ws_url, ChainConfig { max_age, simulate_in, limits: CacheLimits::DEFAULT }).chain
    }

    /// A cache over the RPC at `rpc_url`, which it reads at `processed`, and its one follower.
    pub fn connect(rpc_url: &str, ws_url: &str, config: ChainConfig) -> FollowedRpc {
        let rpc = RpcClient::new_with_commitment(rpc_url.to_owned(), CommitmentConfig::processed());

        Self::build(rpc, ws_url, config)
    }

    /// A cache and its one follower.
    pub fn build(rpc: RpcClient, ws_url: &str, config: ChainConfig) -> FollowedRpc {
        let inner = Inner {
            rpc: Metered::new(rpc),
            ws_url: ws_url.to_owned(),
            max_age: config.max_age,
            state: std::sync::Mutex::new(State::new(&config.limits)),
            commands: Commands::new(),
            simulator: (config.simulate_in == SimulateIn::Process)
                .then(|| simulator::Simulator::new(config.limits.simulator_bytes)),
            confirmed_blockhash: tokio::sync::Mutex::new(None),
            finalized_blockhash: tokio::sync::Mutex::new(None),
            slot_time: tokio::sync::Mutex::new(None),
        };

        let inner = Arc::new(inner);

        FollowedRpc { chain: Self { inner: Arc::clone(&inner) }, follower: Follower { inner } }
    }

    pub fn calls(&self) -> RpcCalls {
        self.inner.rpc.snapshot()
    }

    /// Simulates on the RPC with signatures unchecked and the blockhash replaced, as the client does.
    /// Whether the service simulates in LiteSVM, which can start a simulation from a stated account.
    pub fn simulates_in_process(&self) -> bool {
        self.inner.simulator.is_some()
    }

    pub(crate) async fn simulate_on_rpc(&self, simulation: &Simulation) -> Result<SimulationResult, ChainError> {
        if !simulation.state.is_empty() {
            return Err(ChainError::Decode("an RPC cannot simulate from a projected state".to_owned()));
        }

        let transaction = rpc::simulation_transaction(simulation)?;
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::SimulateTransaction, 1)?);
        let response =
            client.simulate_transaction_with_config(&transaction, rpc::simulation_config(simulation)).await?;

        Ok(rpc::simulation_result(response.value)?)
    }

    /// A `confirmed` blockhash, as a signer needs, at most [`BLOCKHASH_MAX_AGE`] old.
    pub async fn latest_blockhash(&self) -> Result<RecentBlockhash, ChainError> {
        self.blockhash(&self.inner.confirmed_blockhash, CommitmentConfig::confirmed()).await
    }

    /// Kora simulates with the exact hash. A finalized hash gives its RPC more time to see it.
    pub async fn latest_finalized_blockhash(&self) -> Result<RecentBlockhash, ChainError> {
        self.blockhash(&self.inner.finalized_blockhash, CommitmentConfig::finalized()).await
    }

    /// A `finalized` blockhash read again, in place of a cached one that Kora did not find.
    pub async fn refreshed_finalized_blockhash(&self) -> Result<RecentBlockhash, ChainError> {
        self.inner.finalized_blockhash.lock().await.take();

        self.latest_finalized_blockhash().await
    }

    async fn blockhash(
        &self,
        cache: &tokio::sync::Mutex<Option<CachedBlockhash>>,
        commitment: CommitmentConfig,
    ) -> Result<RecentBlockhash, ChainError> {
        let mut cached = cache.lock().await;

        if let Some(cached) = cached.as_ref().filter(|cached| cached.read_at.elapsed() < BLOCKHASH_MAX_AGE) {
            return Ok(cached.recent);
        }

        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetLatestBlockhash, 1)?);
        let read_at = Instant::now();
        let (blockhash, last_valid_block_height) = client.get_latest_blockhash_with_commitment(commitment).await?;
        let recent = RecentBlockhash { blockhash, last_valid_block_height };
        *cached = Some(CachedBlockhash { read_at, recent });

        Ok(recent)
    }

    /// The `confirmed` block height, against which a blockhash's `last_valid_block_height` expires.
    pub async fn block_height(&self) -> Result<u64, ChainError> {
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetBlockHeight, 1)?);

        Ok(client.get_block_height_with_commitment(CommitmentConfig::confirmed()).await?)
    }

    /// The cluster's slot time over its last [`SLOT_TIME_SAMPLES`] minutes, read again after
    /// [`SLOT_TIME_MAX_AGE`].
    pub async fn slot_time(&self) -> Result<SlotTime, ChainError> {
        let mut cached = self.inner.slot_time.lock().await;
        if let Some(fresh) = cached.filter(|cached| cached.read_at.elapsed() < SLOT_TIME_MAX_AGE) {
            return Ok(fresh.slot_time);
        }

        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetRecentPerformanceSamples, 1)?);
        let samples = client.get_recent_performance_samples(Some(SLOT_TIME_SAMPLES)).await?;
        let slots = samples.iter().map(|sample| sample.num_slots).fold(0u64, u64::saturating_add);
        let seconds = samples.iter().map(|sample| u64::from(sample.sample_period_secs)).fold(0u64, u64::saturating_add);
        let slot_time = SlotTime::measured(slots, seconds)
            .ok_or_else(|| ChainError::Decode("the cluster gave no performance sample".to_owned()))?;
        *cached = Some(CachedSlotTime { read_at: Instant::now(), slot_time });

        Ok(slot_time)
    }

    /// The genesis hash, which names the cluster that the RPC serves.
    pub async fn genesis_hash(&self) -> Result<Address, ChainError> {
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetGenesisHash, 1)?);

        Ok(Address(client.get_genesis_hash().await?.to_bytes()))
    }

    /// The address of each account of `program` that is `data_len` bytes long and holds every
    /// `matches`, from one `getProgramAccounts` call. The call reads no data, and the cache holds
    /// nothing of it.
    pub async fn program_addresses(
        &self,
        program: &Address,
        data_len: u64,
        matches: &[BytesAt<'_>],
    ) -> Result<Vec<Address>, ChainError> {
        let filters = matches
            .iter()
            .map(|BytesAt { offset, bytes }| RpcFilterType::Memcmp(Memcmp::new_base58_encoded(*offset, bytes)))
            .chain([RpcFilterType::DataSize(data_len)])
            .collect();
        let config = RpcProgramAccountsConfig {
            filters: Some(filters),
            account_config: RpcAccountInfoConfig {
                encoding: Some(UiAccountEncoding::Base64),
                data_slice: Some(UiDataSliceConfig { offset: 0, length: 0 }),
                commitment: Some(CommitmentConfig::processed()),
                ..RpcAccountInfoConfig::default()
            },
            ..RpcProgramAccountsConfig::default()
        };

        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetProgramAccounts, 1)?);
        let listed = client.get_program_ui_accounts_with_config(&rpc::solana_address(*program), config).await?;

        Ok(listed.iter().map(|(key, _)| Address(key.to_bytes())).collect())
    }

    /// Sends a signed transaction and waits until it is confirmed.
    pub async fn send(&self, transaction: &VersionedTransaction) -> Result<Signature, ChainError> {
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::SendTransaction, 1)?);

        Ok(client.send_and_confirm_transaction(transaction).await?)
    }
}
