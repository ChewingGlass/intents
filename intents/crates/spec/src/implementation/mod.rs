//! The implementation. `wire` holds the stored structs, with their decoders beside them in
//! `account` and `segment`. `view` finds tables in a document without copying them.

mod account;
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
mod inputs;
mod landed;
mod names;
mod payload;
mod read;
mod read_bindings;
mod segment;
mod shielded;
mod stated_signers;
mod validate;
mod view;
mod wire;

pub use account::AddressSource;
pub use applies_messages::AppliesMessagesDocV1;
pub use binding::{check_step_binding, BindingError, StepBinding, RECOVERY_BIT};
pub use compute::{BinaryOp, ComputeDocV1, ComputeNode, ComputeNodeV1, ComputeOp};
pub use declarations::{
    AccountKindV1, AuthorityV1, DeclarationsDocV1, FunderSlotV1, KEY_BYTES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES,
    MAX_TAG_BYTES,
};
pub use derived::{DerivedStepIntent, StepVersions};
pub use flow::{
    ConditionKind, ConditionV1, DeclaredFlowTier, DocumentRefV1, FlowDocV1, StepInputV1, StepV1, StepValue, Submitter,
    NO_CONDITION, STEP_FACT_NULLIFIERS,
};
#[cfg(not(target_os = "solana"))]
pub use guarantees::{check_flow_guarantees, FlowDocuments, GuaranteeError, StepDocuments};
pub use inputs::{BindingInput, BindingInputV1, ImplementationInputsDocV1};
pub use landed::{
    EventCondition, EventFieldV1, EventFilterV1, EventLayout, EventType, EventTypeKind, EventTypeV1, EventV1,
    LandedDocV1, LandedKind, LandedSource, LandedV1, OutcomeOutputV1, OutcomeV1, MAX_EVENT_LAYOUT_NODES,
    PATH_SEPARATOR,
};
pub use names::{NameV1, NamesDocV1};
pub use read::{ReadDocV1, ReadOutputV1};
pub use read_bindings::{ReadBindingV1, ReadBindingsDocV1};
pub use segment::Segment;
pub use shielded::{ShieldedDocV1, ShieldedEntry, ShieldedProtocol};
pub use stated_signers::{StatedSigners, StatedSignersDocV1};
pub use view::Implementation;
pub use wire::{
    AccountV1, AppliesKind, AppliesV1, Encoding, ImplementationDocV1, InstructionV1, OptionEquals, OutputBindingV1,
    RecipeKind, SegmentV1, COPTION_SOME, EXTENSION_BYTES, OPTION_EQUALS_BYTES,
};

#[cfg(test)]
pub(crate) use wire::{AccountSourceKind, SegmentSourceKind};
