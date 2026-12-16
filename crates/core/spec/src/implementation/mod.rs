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
pub use binding::{check_step_binding, BindingError, StepBinding, RECOVERY_BIT};
pub use compute::ComputeNodeV1;
#[cfg(not(target_os = "solana"))]
pub use compute::{BinaryOp, ComputeNode, ComputeOp};
pub use declarations::{
    key_fits_after_tag, kind_name_fits, AccountKindV1, AuthorityV1, FunderSlotV1, KEY_BYTES, MAX_KIND_NAME_BYTES,
    MAX_MATCH_BYTES, MAX_TAG_BYTES,
};
pub use derived::{DerivedStepIntent, StepVersions};
pub use flow::{DeclaredFlowTier, DocumentRefV1, StepInputV1, StepV1};
#[cfg(not(target_os = "solana"))]
pub use guarantees::{check_flow_guarantees, FlowDocuments, GuaranteeError, StepDocuments};
pub use inputs::ImplementationInputKindV1;
pub use landed::{EventFieldV1, EventFilterV1, EventTypeV1, EventV1, LandedV1, OutcomeV1, PATH_SEPARATOR};
#[cfg(not(target_os = "solana"))]
pub use landed::{EventLayout, EventTypeKind, LandedKind, LandedSource};
pub use names::NameV1;
pub use read_bindings::ReadBindingV1;
pub use segment::Segment;
pub use shielded::{ShieldedEntry, ShieldedProtocol, ShieldedV1};
pub use stated_signers::{StatedSigners, StatedSignersV1};
pub use view::Implementation;
pub use wire::{
    AccountV1, AppliesKind, AppliesV1, Encoding, ImplementationDocV1, InstructionV1, OutputBindingV1, RecipeKind,
    SegmentV1, EXTENSION_BYTES,
};

#[cfg(test)]
pub(crate) use wire::{AccountSourceKind, SegmentSourceKind};
