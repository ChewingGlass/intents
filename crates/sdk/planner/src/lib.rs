//! Turns an intent into a plan, with no IO. The planner returns each fetch, each simulation, and each
//! remote call that the plan needs, and its caller answers them. The client answers with RPC, and the service answers
//! from its cache and its own simulator. Both run the same planner.
//!
//! ```
//! use intents_planner::{
//!     Account, AccountMap, Plan, PlanError, PlanRequest, Planner, RemoteAnswer, RemoteCall, ShieldedCall, Simulation,
//!     SimulationResult, Step,
//! };
//! use intents_spec::Address;
//!
//! trait Rpc {
//!     fn get_multiple_accounts(&self, addresses: &[Address]) -> Vec<Option<Account>>;
//!     fn simulate(&self, simulation: &Simulation) -> SimulationResult;
//!     fn call(&self, call: &RemoteCall) -> RemoteAnswer;
//!     fn shield(&self, call: &ShieldedCall) -> RemoteAnswer;
//! }
//!
//! fn plan(rpc: &impl Rpc, request: &PlanRequest<'_>, scratch: Address) -> Result<Plan, PlanError> {
//!     let mut planner = Planner::new(request, scratch)?;
//!     let mut accounts = AccountMap::default();
//!
//!     loop {
//!         match planner.next(&accounts)? {
//!             Step::Fetch(addresses) => accounts.insert_fetched(&addresses, rpc.get_multiple_accounts(&addresses)),
//!             Step::Simulate(simulation) => planner.simulated(rpc.simulate(&simulation))?,
//!             Step::Call(call) => planner.called(rpc.call(&call))?,
//!             Step::Shield(call) => planner.called(rpc.shield(&call))?,
//!             Step::Done(plan) => return Ok(*plan),
//!         }
//!     }
//! }
//! ```
//!
//! A provider's signed transaction runs as its own message, of any version. Every other simulation,
//! such as a builder call, runs as a v1 transaction. A builder call runs as a v1 transaction that first creates scratch, then calls the builder with
//! scratch last. The simulation checks no signatures and lands nothing, so scratch needs no keypair
//! and no one pays its rent.

mod accounts;
mod base_units;
mod bound_output;
mod builder_pins;
mod chained;
mod error;
mod execute;
mod heap;
mod input_accounts;
mod instruction;
pub mod json;
mod labels;
mod measured;
mod nested;
mod plan;
mod planner;
mod programs;
mod projection;
mod read;
mod read_json;
mod registry;
mod remote;
mod run_first;
mod segment;
mod shielded;
mod simulation;
mod stated_execute;
mod transaction;
mod unmet;
mod verification;
mod version_age;
pub mod wire;
use verification as verifier;
mod verify;

#[cfg(test)]
mod chained_text_tests;
#[cfg(test)]
mod input_default_tests;
#[cfg(test)]
mod message_tests;
#[cfg(test)]
mod quote_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod test_support;

pub use accounts::{Account, AccountMap};
pub use base_units::{BaseUnitError, BaseUnitStep, BaseUnits, MAX_RESOLVE_ROUNDS};
pub use bound_output::{BoundOutputSearch, BoundOutputStep};
pub use chained::{unmeasured_inputs, Estimates};
pub use error::{Limit, PlanError};
pub use execute::{fee_only_execute, scope_reads, FeeOnlyWindow};
pub use instruction::{AccountMeta, IndexedInstructionsWriter, Instruction};
pub use labels::PlannedLabels;
pub use measured::{
    absence_text, measured_json, measured_mints, measured_outputs, LandedIntent, LandedTransaction, MeasuredMint,
    MeasuredOutput,
};
pub use nested::{stored_display, StoredDisplay};

pub use intents_compiler::Delivery;
pub use intents_spec::invocation::execute_args::ChainedInputV1;
pub use plan::{
    ChainedAmount, ChainedMeasurement, Digests, KeptOutput, MeasuredOutputMint, Plan, PlannedIntent, SignerInput,
};
pub use planner::{PlanRequest, Planner, Step};
pub use programs::{
    clock_slot, clock_unix_seconds, ASSOCIATED_TOKEN_PROGRAM, CLOCK_SYSVAR, SYSVAR_OWNER, TOKEN_2022_PROGRAM,
    TOKEN_PROGRAM,
};
pub use read::{Funder, ReadAmount, ReadRequest, ReadResult, ReadStep, Reader};
pub use read_json::{outputs_json, outputs_with_amounts_json};
pub use registry::REGISTRY_PROGRAM;
pub use remote::{
    FrozenTransaction, InputValue, ProviderSignature, RemoteAnswer, RemoteBody, RemoteCall, RemoteInput, RemoteOutput,
    VerifiedProvider,
};
pub use run_first::{RunFirstAction, RunFirstInput};

pub use intents_engine::{Absence, MeasuredValue, Payers, SignerKind, TokenBalance};
pub use intents_render::{utc_time, with_decimals, Name, Names};
pub use shielded::{ShieldedCall, ShieldedCircuit, ShieldedLeg, ShieldedNote, ShieldedSpend};
pub use simulation::{FixedMessage, ReturnData, Simulation, SimulationResult};
pub use transaction::{
    estimated_fee, Budget, RequiredSignature, SignerRole, Transaction, COMPUTE_BUDGET_PROGRAM, DEFAULT_HEAP_SIZE,
    MAX_HEAP_SIZE,
};
pub use unmet::{explained, failed_check};
pub use verifier::{
    passed_steps, render_landed_call, render_review_call, supplied_instructions, verify_transaction, DirectSigners,
    LandedCall, LandedCallStep, PassedStep, RenderedCall, Reviewer, VerifiedIntent, VerifiedTransaction, VerifyError,
    VerifyStep,
};
pub use version_age::{
    governing_minimum, resolve_caret, HeldBack, MinimumAge, Resolved, ScopeRead, SlotTime, Unresolved, VersionAge,
};

/// The compiled documents of one intent.
#[derive(Clone, Copy, Debug)]
pub struct IntentDocuments<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
    pub intent: &'a [u8],
    /// Each stored `execute` that an intent output names, in order, as a [`intents_spec::Versioned`]
    /// instruction data. Without it, the message says that nothing checks the stored transaction.
    pub nested: &'a [Vec<u8>],
    /// The inputs that read a measured output of an earlier intent of the request. `intent` states zero
    /// for each one.
    pub chained: &'a [ChainedInputV1],
}
