use crate::rpc;

use solana_commitment_config::CommitmentConfig;
use solana_rpc_client::rpc_client::RpcClient;

use sdp_intents_planner::{
    Account, AccountMap, Plan, PlanRequest, Planner, ProviderSignature, ReadRequest, ReadResult, ReadStep, Reader,
    RemoteAnswer, Simulation, SimulationResult, Step, VerifiedProvider,
};

use sdp_intents_spec::Address;

use crate::message::WireMessage;
use crate::remote::frozen_from_parts;
use crate::verify_rpc::VerificationAccounts;
use crate::{fresh_address, instructions_only, prepared, ClientError, Prepared};
/// A read takes at most 4 `read` address levels and 4 builder rounds, and one fetch of its mints.
const MAX_READ_ROUNDS: usize = 10;

pub struct Client {
    pub(crate) rpc: RpcClient,
    pub(crate) signing_rpc: Option<String>,
}

impl Client {
    /// Reads and simulates at `processed`, as the service does.
    pub fn new(url: impl ToString) -> Self {
        Self { rpc: RpcClient::new_with_commitment(url.to_string(), CommitmentConfig::processed()), signing_rpc: None }
    }

    /// Sets the independent RPC for signing review. Planning still uses the primary RPC.
    pub fn with_signing_rpc(mut self, url: impl ToString) -> Self {
        self.signing_rpc = Some(url.to_string());

        self
    }

    pub fn prepare(&self, request: &PlanRequest<'_>) -> Result<Prepared, ClientError> {
        let plan = self.plan(request, None, &VerificationAccounts::Single(&self.rpc))?;
        let (blockhash, last_valid_block_height) =
            self.rpc.get_latest_blockhash_with_commitment(CommitmentConfig::confirmed())?;

        prepared(plan, blockhash, last_valid_block_height)
    }

    /// The plan with no message, for a caller that compiles the instructions into its own
    /// transaction. It reads no blockhash.
    pub fn prepare_instructions(&self, request: &PlanRequest<'_>) -> Result<Prepared, ClientError> {
        instructions_only(self.plan(request, None, &VerificationAccounts::Single(&self.rpc))?)
    }

    /// Plans `request` again with the provider's transaction as the endpoint's answer, as its signer
    /// verifies it: every postcondition and payer rule is checked in a new simulation. The result
    /// exists only when the plan consumed exactly `message`. Its message must be the one that the
    /// signer was shown.
    pub fn verify_provider_transaction(
        &self,
        request: &PlanRequest<'_>,
        message: &[u8],
        presigned: Vec<ProviderSignature>,
    ) -> Result<VerifiedProvider, ClientError> {
        let accounts = VerificationAccounts::for_signing(self)?;
        let wire = WireMessage::parse(message)?;
        let tables = accounts.lookup_tables(&wire.lookup_tables())?;
        let frozen = frozen_from_parts(&wire, presigned, &tables)?;
        let plan = self.plan(request, Some(RemoteAnswer::transaction(frozen, Vec::new())), &accounts)?;

        Ok(VerifiedProvider::of(plan, message)?)
    }

    /// The planner's loop. A remote call takes `answer` when it is set, and the endpoint otherwise.
    fn plan(
        &self,
        request: &PlanRequest<'_>,
        answer: Option<RemoteAnswer>,
        source: &VerificationAccounts<'_>,
    ) -> Result<Plan, ClientError> {
        let mut planner = Planner::new(request, fresh_address())?;
        let mut accounts = AccountMap::default();

        loop {
            match planner.next(&accounts)? {
                Step::Fetch(addresses) => accounts.insert_fetched(&addresses, source.read(&addresses)?),
                Step::Simulate(simulation) => planner.simulated(self.simulate(&simulation)?)?,
                Step::Call(call) => match &answer {
                    Some(answer) => planner.called(answer.clone())?,
                    None => planner.called(self.call_remote(&call)?)?,
                },
                Step::Shield(_) => match &answer {
                    Some(answer) => planner.called(answer.clone())?,
                    None => {
                        return Err(ClientError::Remote(
                            "a shielded spend needs the spender's shielded keys, which this client does not hold"
                                .to_owned(),
                        ))
                    }
                },
                Step::Done(plan) => return Ok(*plan),
            }
        }
    }

    /// Each account at `addresses`, in order, with `getMultipleAccounts` split at 100.
    pub fn accounts(&self, addresses: &[Address]) -> Result<Vec<Option<Account>>, ClientError> {
        self.fetch(addresses)
    }

    pub(crate) fn fetch(&self, addresses: &[Address]) -> Result<Vec<Option<Account>>, ClientError> {
        rpc::fetch_accounts(&self.rpc, addresses, CommitmentConfig::processed())
    }

    /// The outputs of a read (`DESIGN.md`, 4.20). A program read's simulation needs a funded fee
    /// payer in `request.funder`, because an RPC cannot give an address lamports.
    pub fn read(&self, request: ReadRequest<'_>) -> Result<ReadResult, ClientError> {
        let mut reader = Reader::new(request, fresh_address())?;
        let mut accounts = AccountMap::default();

        for _ in 0..MAX_READ_ROUNDS {
            match reader.next(&accounts)? {
                ReadStep::Fetch(addresses) => {
                    let fetched = self.fetch(&addresses)?;
                    accounts.insert_fetched(&addresses, fetched);
                }
                ReadStep::Simulate(simulation) => reader.simulated(self.simulate(&simulation)?)?,
                ReadStep::Call(_) => return Err(ClientError::Compile("a remote read needs the service".to_owned())),
                ReadStep::Done(result) => return Ok(*result),
            }
        }

        Err(ClientError::Compile(format!("the read needs more than {MAX_READ_ROUNDS} rounds")))
    }

    /// An RPC cannot set accounts before it simulates, so a simulation that starts from a projected
    /// state needs the service's simulator.
    fn simulate(&self, simulation: &Simulation) -> Result<SimulationResult, ClientError> {
        if !simulation.state.is_empty() {
            return Err(ClientError::Compile("an RPC cannot simulate from a projected state".to_owned()));
        }

        let transaction = rpc::simulation_transaction(simulation)?;
        let response = self.rpc.simulate_transaction_with_config(&transaction, rpc::simulation_config(simulation))?;

        rpc::simulation_result(response.value)
    }
}
