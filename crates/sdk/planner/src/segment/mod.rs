//! Plans one intent's segment of the transaction. Each simulation runs the earlier segments first,
//! so a builder, the rendered values, and the checks read the state after them.
//!
//! A segment takes one simulation: the `execute` of the earlier steps and its own, or the built
//! instructions after the earlier ones. Its step holds a placeholder rent cap, because only the
//! simulation shows the rent. The planner checks the postconditions and the payer rules against it,
//! then builds the step again with the rent that it measured (`execute.rs`). The landed transaction
//! differs from the simulated one only in that number, and a smaller cap that the rent fits passes
//! the same way.

use intents_engine::{Recipe, Rent};
use intents_spec::Address;

use crate::execute::{BundleTerms, ExecuteStep};
use crate::labels::PlannedLabels;
use crate::output_intent::OutputIntentPlanner;
use crate::plan::{Built, PlannedIntent};
use crate::remote::RemoteCall;
use crate::shielded::{ShieldedCall, ShieldedSpend};
use crate::simulation::StagedCall;
use crate::stated_build::StatedBuildPlanner;
use crate::{Account, Digests, FrozenTransaction, Instruction, OutputIntent, RequiredSignature, Simulation};
use intents_render::MessagePart;

/// A builder asks for accounts in at most 4 rounds. The census needs at most 3.
pub(crate) const MAX_BUILDER_ROUNDS: usize = 4;

/// The segments before this one: their instructions and steps, the fee of their simulation, and the
/// chain after them.
pub(crate) struct Earlier<'e, C> {
    pub(crate) instructions: &'e [Instruction],
    pub(crate) steps: &'e [ExecuteStep],
    pub(crate) terms: &'e BundleTerms,
    pub(crate) fee: u64,
    pub(crate) chain: &'e C,
    /// What a spend that runs with the intents leaves, which every simulation starts from.
    pub(crate) state: &'e [(Address, Account)],
}

pub(crate) enum SegmentStep {
    Fetch(Vec<Address>),
    Simulate(Simulation),
    Call(RemoteCall),
    Shield(ShieldedCall),
    Planned(Box<Segment>),
}

/// A planned segment, and the simulation of the transaction up to its end.
pub(crate) struct Segment {
    pub(crate) intent: PlannedIntent,
    /// The intent's part of the plan message.
    pub(crate) message: MessagePart,
    pub(crate) delivered: Delivered,
    pub(crate) built: Vec<Instruction>,
    pub(crate) frozen: Option<FrozenTransaction>,
    pub(crate) signatures: Vec<RequiredSignature>,
    pub(crate) observed: Vec<ObservedAccount>,
    pub(crate) fee: u64,
    pub(crate) units_consumed: u64,
    /// The units of each top-level instruction of the simulation, which ran the transaction so far.
    pub(crate) units_by_instruction: Vec<Option<u64>>,
    pub(crate) loaded_accounts_data_size: Option<u32>,
}

/// How the transaction runs a segment's built instructions.
pub(crate) enum Delivered {
    /// At the top level, with no onchain check.
    BuiltOnly,
    /// At the top level, as a `runs: direct` intent. A verifier passes the step to its check.
    Direct(ExecuteStep),
    /// Inside `execute`, which builds the step again and checks it.
    Execute(ExecuteStep),
}

/// How a segment runs, which its delivery and its implementation fix.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentForm {
    BuiltOnly,
    Direct,
    Execute,
}

pub(crate) struct ObservedAccount {
    pub(crate) address: Address,
    pub(crate) after: Account,
}

/// Where a segment sits in the plan, and what it shares with the other segments.
#[derive(Clone, Copy)]
pub(crate) struct SegmentPlace<'a> {
    /// Any address that holds no account, where a builder simulation writes its result.
    pub(crate) scratch: Address,
    pub(crate) labels: Option<Address>,
    pub(crate) display_names: &'a [intents_render::Name],
    pub(crate) delivery: crate::Delivery,
}

pub(crate) struct SegmentPlanner<'a> {
    recipe: Recipe<'a>,
    intent: &'a [u8],
    output_intents: &'a [OutputIntent<'a>],
    digests: Digests,
    priority_fee_lamports: u64,
    /// The account that pays a builder simulation's fee and scratch rent.
    pub(crate) funder: Address,
    pub(crate) form: SegmentForm,
    scratch: Address,
    /// The signer's book, whose labels the message prints.
    labels: Option<Address>,
    /// The labels that only the display prints, after the book's.
    display_names: &'a [intents_render::Name],
    delivery: crate::Delivery,
    extra_accounts: Vec<Address>,
    builder_simulations: usize,
    /// The stated intent's build, which the builder names as `{builder.intent}`, once planned.
    stated_build: Option<Vec<u8>>,
    state: State<'a>,
}

enum State<'a> {
    Resolving,
    /// The planner builds the stated intent before the builder runs.
    Stating(Box<StatedBuildPlanner>),
    Building,
    /// A simulation of a builder call has no answer yet.
    AwaitingBuilder(StagedCall),
    /// The remote endpoint has no answer yet.
    AwaitingRemote,
    /// The caller has not built the spend of this statement yet.
    AwaitingSpend(Box<ShieldedSpend>),
    Built(Box<Built>),
    /// The segment is built, and the planner plans the output intent of its next intent output.
    OutputIntentPlanning(Box<OutputIntentPlanning<'a>>),
    AwaitingChecks(Box<Checking>),
    Planned(Box<Segment>),
    Finished,
}

struct OutputIntentPlanning<'a> {
    built: Built,
    current: OutputIntentPlanner<'a>,
}

/// The segment, simulated after the earlier segments, with what the plan needs once the simulation
/// passes.
struct Checking {
    built: Built,
    program_data: Vec<Address>,
    /// The cluster's rent, which bounds what a payer funds.
    rent: Rent,
    result: Option<crate::execute::ResultTopUp>,
    earlier_fee: u64,
    /// The fee of the transaction up to this segment, for a simulation that reports none.
    estimated_fee: u64,
    observe: Vec<Address>,
    before: Vec<Account>,
    guarantees: Vec<String>,
    message: MessagePart,
    /// The mints and the organization that the message names, and the signer's book when the
    /// message prints one of its labels.
    message_accounts: Vec<Address>,
    labels: Option<PlannedLabels>,
    display: String,
    signatures: Vec<RequiredSignature>,
    signer_inputs: Vec<crate::SignerInput>,
}

mod construction;
mod result;
mod simulation;
pub(crate) use construction::{staged, Staged};
use result::StepPart;
