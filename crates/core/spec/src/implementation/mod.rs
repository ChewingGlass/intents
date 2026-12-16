//! The implementation. [`ImplementationDoc`] is the spec of the stored form. `#[document]` lays out
//! the fixed part from it, with the tables after it in field order and the pool last, and
//! generates one accessor for each table. `wire` and the files beside it hold the entry types.

mod account;
mod applies;
mod applies_messages;
mod binding;
mod compute;
mod declarations;
mod derived;
mod flow;
/// Offchain only: the compiler and the service prove a flow's guarantees. Its frame exceeds the SBF
/// stack limit.
#[cfg(not(target_os = "solana"))]
mod guarantees;
#[cfg(not(target_os = "solana"))]
mod hints;
mod inputs;
mod landed;
mod names;
mod read_bindings;
mod segment;
mod shielded;
mod stated_signers;
mod validate;
mod view;
mod wire;

pub use account::AddressSource;
pub use applies::{Applies, AppliesKind, AppliesV1, CheckedInputs, Discriminator, MAX_DISCRIMINATOR_BYTES};
pub use binding::{check_step_binding, BindingError, StepBinding, RECOVERY_BIT};
#[cfg(not(target_os = "solana"))]
pub use compute::{BinaryNode, BinaryOp};
pub use compute::{ComputeNode, ComputeNodeV1};
pub use declarations::{
    key_fits_after_tag, kind_name_fits, AccountKindV1, AuthorityV1, FunderSlotV1, KEY_BYTES, MAX_KIND_NAME_BYTES,
    MAX_MATCH_BYTES, MAX_TAG_BYTES,
};
pub use derived::{DerivedStepIntent, StepVersions};
pub use flow::{DeclaredFlowTier, DocumentRefV1, StepInputV1, StepV1};
#[cfg(not(target_os = "solana"))]
pub use guarantees::{check_flow_guarantees, FlowDocuments, GuaranteeError, StepDocuments};
pub use inputs::ImplementationInputKindV1;
pub use landed::{
    EventFieldV1, EventFilterV1, EventType, EventTypeV1, EventV1, LandedSource, LandedV1, OutcomeV1, PATH_SEPARATOR,
};
#[cfg(not(target_os = "solana"))]
pub use landed::{EventLayout, LocatedField};
pub use names::{NameAddress, NameV1};
pub use read_bindings::ReadBindingV1;
pub use segment::Segment;
pub use shielded::{ShieldedEntry, ShieldedProtocol, ShieldedV1};
pub use stated_signers::{StatedSigners, StatedSignersV1};
pub use view::Implementation;
pub use wire::{AccountFlags, AccountV1, Encoding, InstructionV1, OutputBindingV1, RecipeKind, SegmentV1};

use crate::layout::{Accounts, Checked, ComputeNodes, Index, Reserved};
use crate::limits::{
    ACCOUNTS, ACCOUNT_KINDS, ADDRESSES, APPLIES, AUTHORITIES, COMPUTE_NODES, EVENTS, EVENT_FIELDS, EVENT_FILTERS,
    EVENT_TYPES, FUNDER_SLOTS, IMPLEMENTATION_INPUTS, INSTRUCTIONS, INSTRUCTION_ACCOUNTS, LITERALS, NAMES, OUTCOMES,
    OUTCOME_OUTPUTS, OUTPUTS, POST_CONDITIONS, READS, READ_INPUTS, SEEDS, SEGMENTS, STEPS, STEP_INPUTS, TEMPLATE_BYTES,
};
use crate::{document, Address, DocumentHeaderV1, DocumentIdV1, InputV1, LiteralV1, PoolRefV1, PostConditionV1};
use crate::{ReadInputV1, Table, Text};
pub use inputs::ImplementationSourcedInputV1;

/// An implementation: how a recipe builds the intent of an interface, and what it checks. This
/// struct is the fixed part as it is stored. `layout.txt` beside it lists each field's offset and
/// size, and a test keeps the two equal. A table of a part that the recipe does not use is empty.
/// An implementation table whose name an interface table also has takes the `implementation_`
/// prefix, so the two tables have different markers.
#[document(kind = Implementation)]
pub struct ImplementationDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The interface and the lowest version of it that this implementation implements.
    pub implements: DocumentIdV1,
    /// The genesis hash of the cluster whose programs the implementation names.
    pub cluster: Address,
    pub recipe_kind: Checked<RecipeKind, 1>,
    #[text(max = TEMPLATE_BYTES)]
    pub name: Text,
    #[text(max = TEMPLATE_BYTES)]
    pub message: Text,
    /// Empty unless the recipe is remote.
    #[text(max = TEMPLATE_BYTES)]
    pub url: Text,
    #[table(max = APPLIES)]
    pub applies_checks: Table<AppliesV1>,
    /// The message that a client shows when an `applies_checks` check fails, one for each check.
    #[table(max = APPLIES, hint)]
    pub applies_messages: Table<Text>,
    #[table(max = POST_CONDITIONS)]
    pub implementation_post_conditions: Table<PostConditionV1>,
    #[table(max = ADDRESSES)]
    pub implementation_addresses: Table<Address>,
    #[table(max = ACCOUNTS)]
    pub accounts: Table<AccountV1>,
    /// The seeds of every PDA, as each `AddressSource::Pda` and the stated signers name a run.
    #[table(max = SEEDS)]
    pub seeds: Table<SegmentV1>,
    #[table(max = INSTRUCTIONS)]
    pub instructions: Table<InstructionV1>,
    #[table(max = INSTRUCTION_ACCOUNTS, owned_by = InstructionV1::accounts)]
    pub instruction_accounts: Table<Index<Accounts>>,
    #[table(max = SEGMENTS, owned_by(InstructionV1::segments = instruction_segments))]
    pub segments: Table<SegmentV1>,
    #[table(max = OUTPUTS)]
    pub output_bindings: Table<OutputBindingV1>,
    #[table(max = LITERALS)]
    pub implementation_literals: Table<LiteralV1>,
    #[table(max = NAMES)]
    pub names: Table<NameV1>,
    #[table(max = EVENTS, hint)]
    pub events: Table<EventV1>,
    #[table(max = EVENT_FIELDS, hint, owned_by = EventV1::fields)]
    pub event_fields: Table<EventFieldV1>,
    #[table(max = EVENT_TYPES, hint)]
    pub event_types: Table<EventTypeV1>,
    #[table(max = OUTPUTS, hint)]
    pub landed: Table<LandedV1>,
    #[table(max = EVENT_FILTERS, hint, owned_by = OutcomeV1::filters)]
    pub event_filters: Table<EventFilterV1>,
    #[table(max = OUTCOMES, hint)]
    pub outcomes: Table<OutcomeV1>,
    #[table(max = OUTCOME_OUTPUTS, hint, owned_by = OutcomeV1::outputs)]
    pub outcome_outputs: Table<LandedV1>,
    #[table(max = COMPUTE_NODES, hint)]
    pub compute_nodes: Table<ComputeNodeV1>,
    /// One node index for each output of the interface, in order. Empty unless the recipe is a read.
    #[table(max = OUTPUTS)]
    pub computed_outputs: Table<Index<ComputeNodes>>,
    #[table(max = READS, hint)]
    pub read_bindings: Table<ReadBindingV1>,
    #[table(max = FUNDER_SLOTS)]
    pub funder_slots: Table<FunderSlotV1>,
    #[table(max = ACCOUNT_KINDS)]
    pub account_kinds: Table<AccountKindV1>,
    #[table(max = AUTHORITIES, owned_by(AccountKindV1::authorities = kind_authorities))]
    pub authorities: Table<AuthorityV1>,
    pub stated_signers: StatedSignersV1,
    /// The inputs that the implementation declares. An intent holds them after the interface's.
    #[table(max = IMPLEMENTATION_INPUTS)]
    pub implementation_inputs: Table<InputV1>,
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_kinds: Table<ImplementationInputKindV1>,
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_sources: Table<ImplementationSourcedInputV1>,
    #[table(max = READ_INPUTS, hint, owned_by(ReadBindingV1::inputs = read_inputs))]
    pub implementation_read_inputs: Table<ReadInputV1>,
    #[table(max = STEPS)]
    pub steps: Table<StepV1>,
    #[table(max = STEP_INPUTS, owned_by(StepV1::inputs = step_inputs, StepV1::recover_inputs = recover_inputs))]
    pub step_inputs: Table<StepInputV1>,
    /// The worst tier of a flow's step implementations. The service refuses a step above it, so a
    /// new step version cannot raise the tier that the interface approved.
    pub flow_max_tier: u8,
    pub shielded: ShieldedV1,
    pub pool: PoolRefV1,
    pub reserved: Reserved<8>,
}

#[cfg(test)]
mod tests {
    use super::ImplementationDoc;
    use crate::layout::describe;

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/implementation/layout.txt");

    /// A change to the layout changes which documents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(ImplementationDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(ImplementationDoc::LAYOUT)).unwrap();
    }
}
