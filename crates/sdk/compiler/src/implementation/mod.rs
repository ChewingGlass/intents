//! Compiles an implementation against its interface.

mod accounts;
mod applies;
mod cluster;
mod compile;
mod compute;
mod declarations;
mod flow;
mod landed;
mod names;
mod outcomes;
mod own_inputs;
mod read;
mod read_bindings;
mod recipe;
mod segments;
#[cfg(test)]
mod tests;
mod validation;
mod write;

pub(crate) use cluster::{cluster_text, read_cluster};
pub(crate) use compile::compile_implementation;

pub use write::guarantee_text;

use intents_spec::wire::{Accounts, ComputeNodes};
use intents_spec::wire::{DocumentIdV1, SemverV1, Text};
use intents_spec::{
    AccountKindV1, AccountV1, AppliesV1, AuthorityV1, ComputeNodeV1, EventFilterV1, FunderSlotV1, InstructionV1,
    LandedV1, LiteralV1, NameV1, OutcomeV1, OutputBindingV1, PostConditionV1, ReadBindingV1, SegmentV1,
    StatedSignersV1, StepInputV1, StepV1,
};
use intents_spec::{ImplementationInputKindV1, ImplementationSourcedInputV1, InputV1, ReadInputV1};
use intents_spec::{Index, SpecError};

use crate::catalog::Catalog;
use crate::event_layout::EventLayout;
use crate::id::Id;
use crate::limits;
use crate::reader::Sink;
use crate::scope::{Field, Schema};
use crate::writer::{AddressTable, Pool};
use applies::AccountHint;

/// An implementation in binary form, with the parts of it that an intent names.
#[derive(Clone, Debug)]
pub struct CompiledImplementation {
    pub id: Id,
    pub version: SemverV1,
    pub document_id: DocumentIdV1,
    /// The interface, at the lowest version that the implementation implements.
    pub implements: DocumentIdV1,
    /// The implementation's own inputs, which an intent holds after the interface's.
    pub own_inputs: Vec<Field>,
    pub bytes: Vec<u8>,
}

/// The own inputs that a published implementation declares.
pub(crate) fn own_input_fields(view: &intents_spec::Implementation<'_>) -> Result<Vec<Field>, SpecError> {
    view.implementation_inputs()?
        .iter()
        .map(|input| {
            let name = core::str::from_utf8(view.text(input.name)?).map_err(|_| SpecError::NameMismatch)?;
            let shape = crate::encoding::Shape { value_type: input.value_type()?, optional: input.optional() };

            Ok(Field { name: name.to_owned(), shape })
        })
        .collect()
}

/// The tables of one implementation, as the compile adds to them. The steps are methods in the files of
/// this module.
struct Build<'c, 's> {
    schema: &'c Schema,
    catalog: &'c Catalog,
    sink: &'s mut Sink,
    pool: Pool,
    addresses: AddressTable,
    accounts: Vec<AccountV1>,
    account_names: Vec<String>,
    seeds: Vec<SegmentV1>,
    segments: Vec<SegmentV1>,
    instructions: Vec<InstructionV1>,
    instruction_accounts: Vec<Index<Accounts>>,
    applies: Vec<AppliesV1>,
    /// The message of each `applies` check, or the default for none.
    applies_messages: Vec<Text>,
    /// The owner hints that name an account, which resolve once the recipe declares its accounts.
    account_hints: Vec<AccountHint>,
    post_conditions: Vec<PostConditionV1>,
    output_bindings: Vec<OutputBindingV1>,
    names: Vec<NameV1>,
    read_bindings: Vec<ReadBindingV1>,
    compute_nodes: Vec<ComputeNodeV1>,
    /// The node of each computed output, in order.
    computed_outputs: Vec<Index<ComputeNodes>>,
    literals: Vec<LiteralV1>,
    /// The value of each `u128` literal, which a compute node reuses, by the literal's index.
    literal_values: Vec<Option<u128>>,
    steps: Vec<StepV1>,
    step_inputs: Vec<StepInputV1>,
    flow_tier: u8,
    step_documents: Vec<flow::StepCompiled<'c>>,
    events: Vec<EventLayout>,
    event_programs: Vec<landed::PendingProgram>,
    landed: Vec<LandedV1>,
    event_filters: Vec<EventFilterV1>,
    outcomes: Vec<OutcomeV1>,
    outcome_outputs: Vec<LandedV1>,
    funder_slots: Vec<FunderSlotV1>,
    account_kinds: Vec<AccountKindV1>,
    authorities: Vec<AuthorityV1>,
    stated_signers: Option<StatedSignersV1>,
    own_inputs: Vec<InputV1>,
    own_input_kinds: Vec<ImplementationInputKindV1>,
    own_input_sources: Vec<ImplementationSourcedInputV1>,
    read_inputs: Vec<ReadInputV1>,
    /// The outputs of each read binding's read interface, in the order of `read_bindings`.
    bound_reads: Vec<own_inputs::BoundRead>,
}

impl<'c, 's> Build<'c, 's> {
    fn new(schema: &'c Schema, catalog: &'c Catalog, sink: &'s mut Sink) -> Self {
        Self {
            schema,
            catalog,
            sink,
            pool: Pool::default(),
            addresses: AddressTable::default(),
            accounts: Vec::new(),
            account_names: Vec::new(),
            seeds: Vec::new(),
            segments: Vec::new(),
            instructions: Vec::new(),
            instruction_accounts: Vec::new(),
            applies: Vec::new(),
            applies_messages: Vec::new(),
            account_hints: Vec::new(),
            post_conditions: Vec::new(),
            output_bindings: Vec::new(),
            names: Vec::new(),
            read_bindings: Vec::new(),
            compute_nodes: Vec::new(),
            computed_outputs: Vec::new(),
            literals: Vec::new(),
            literal_values: Vec::new(),
            steps: Vec::new(),
            step_inputs: Vec::new(),
            flow_tier: 0,
            step_documents: Vec::new(),
            events: Vec::new(),
            event_programs: Vec::new(),
            landed: Vec::new(),
            event_filters: Vec::new(),
            outcomes: Vec::new(),
            outcome_outputs: Vec::new(),
            funder_slots: Vec::new(),
            account_kinds: Vec::new(),
            authorities: Vec::new(),
            stated_signers: None,
            own_inputs: Vec::new(),
            own_input_kinds: Vec::new(),
            own_input_sources: Vec::new(),
            read_inputs: Vec::new(),
            bound_reads: Vec::new(),
        }
    }

    /// `value` as a `u8`, or a finding. Every index that the build narrows goes through it.
    fn fit(&mut self, value: usize, what: &str) -> Option<u8> {
        limits::fit_u8(value, "", what, self.sink)
    }

    /// The entries `first..end` of a table, or a finding.
    fn range<M>(&mut self, first: usize, end: usize, what: &str) -> Option<intents_spec::Range<M>> {
        match intents_spec::Range::try_new(first, end) {
            Ok(range) => Some(range),
            Err(_) => {
                limits::check(self.sink, "", what, end, usize::from(u8::MAX));
                None
            }
        }
    }
}
