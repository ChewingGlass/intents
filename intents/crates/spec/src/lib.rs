//! The binary form of SDP intents: interfaces, implementations, and intents.
//!
//! Read a document with its view. [`Interface::parse`], [`Implementation::parse`], and
//! [`Intent::parse`] validate the bytes once, then each accessor returns entries in place. An entry
//! decodes its variant on demand into a small `Copy` value, such as [`AddressSource`] or
//! [`Segment`]. Nothing allocates, so a program can read a document inside its 4 KB stack frame.
//!
//! ```
//! use sdp_intents_spec::{AddressSource, Implementation, SpecError};
//!
//! fn count_derived_accounts(bytes: &[u8]) -> Result<usize, SpecError> {
//!     let implementation = Implementation::parse(bytes)?;
//!     let mut derived = 0;
//!
//!     for account in implementation.accounts()? {
//!         if let AddressSource::Pda { .. } | AddressSource::Ata { .. } = account.address()? {
//!             derived += 1;
//!         }
//!     }
//!
//!     Ok(derived)
//! }
//! ```
//!
//! [`wire`] holds the stored layouts, which a writer such as `sdp-intents-compiler` lays out.
//! [`builder`] holds what a builder program returns. The design is in
//! `packages/sdp-intents/DESIGN.md`, sections 4.2 and 4.9.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

mod account;
mod address;
pub mod builder;
mod circuit;
pub mod cluster;
mod code;
mod counts;
mod document;
mod error;
mod implementation;
mod input_schema;
mod intent;
mod interface;
pub mod labels;
pub mod limits;
mod literal;
pub mod mint;
mod name;
mod pod;
mod post_condition;
mod refs;
mod region;
pub mod registry;
mod role;
pub mod scratch;
pub mod template;
pub mod text;
pub mod token;
pub mod unambiguous;
mod value_type;
pub mod verify_args;
pub mod whirlpool;

#[cfg(test)]
mod test_support;

pub use account::{account_fixed, account_fixed_mut};
pub use address::Address;
pub use circuit::{Circuit, ProofSystem};
pub use error::SpecError;
#[cfg(not(target_os = "solana"))]
pub use implementation::{check_flow_guarantees, FlowDocuments, GuaranteeError, StepDocuments};
pub use implementation::{
    check_step_binding, AddressSource, AppliesKind, BinaryOp, BindingError, BindingInput, ComputeNode, ComputeOp,
    ConditionKind, DeclaredFlowTier, DerivedStepIntent, Encoding, EventCondition, EventLayout, EventType,
    EventTypeKind, Implementation, LandedKind, LandedSource, OptionEquals, RecipeKind, Segment, ShieldedEntry,
    ShieldedProtocol, StatedSigners, StepBinding, StepValue, StepVersions, Submitter, COPTION_SOME, EXTENSION_BYTES,
    KEY_BYTES, MAX_EVENT_LAYOUT_NODES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES, MAX_TAG_BYTES, OPTION_EQUALS_BYTES,
    PATH_SEPARATOR, RECOVERY_BIT,
};
pub use input_schema::{InputField, InputSchema};
pub use intent::{Intent, IntentOptions};
pub use interface::{
    check_keywords, check_minor_successor, display_verb, AmountUnit, CompatError, InputSource, InputSourceKind,
    Interface, KeywordError, Rank, MAX_KEYWORDS, MAX_KEYWORD_LEN,
};
pub use name::{DocumentName, NameHasher};
pub use post_condition::CheckKind;
pub use refs::{ValueRef, ValueSource};
pub use registry::{is_id_part, version_seeds, END_INTENT, LABEL_BUNKER_VAULT, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
pub use role::AccountRole;
pub use template::{Placeholder, Template, TemplatePart, TemplateScope};
pub use value_type::{BaseType, ValueType};

/// The stored layout of each document: the fixed parts, the entry types, and the integers they
/// hold. A view returns these entries in place. A writer, such as the compiler, lays them out.
pub mod wire {
    pub use crate::circuit::CircuitDocV1;
    pub use crate::document::{
        DocumentHeaderV1, DocumentIdV1, DocumentKind, SemverV1, CHECKS_MINOR, COMPUTE_MINOR, DECLARATIONS_MINOR,
        ENSURE_MINOR, EXTENSION_MINOR, GUARANTEES_MINOR, IMPLEMENTATION_INPUTS_MINOR, INPUT_RANK_MINOR, LANDED_MINOR,
        LITERAL_MINTS_MINOR, MAGIC, NAMES_MINOR, NESTED_MINOR, OPTIONAL_OUTPUTS_MINOR, OPTION_EQUALS_MINOR,
        READ_BINDINGS_MINOR, SOURCES_MINOR, SPEC_MAJOR, SPEC_MINOR, SUGGESTIONS_MINOR,
    };
    pub use crate::implementation::{AccountKindV1, AuthorityV1, DeclarationsDocV1, FunderSlotV1, StatedSignersDocV1};
    pub use crate::implementation::{
        AccountV1, AppliesV1, ConditionV1, DocumentRefV1, FlowDocV1, ImplementationDocV1, InstructionV1,
        OutputBindingV1, ReadDocV1, ReadOutputV1, SegmentV1, ShieldedDocV1, StepInputV1, StepV1, NO_CONDITION,
        STEP_FACT_NULLIFIERS,
    };
    pub use crate::implementation::{AppliesMessagesDocV1, ReadBindingV1, ReadBindingsDocV1};
    pub use crate::implementation::{BindingInputV1, ImplementationInputsDocV1};
    pub use crate::implementation::{ComputeDocV1, ComputeNodeV1, NameV1, NamesDocV1};
    pub use crate::implementation::{
        EventFieldV1, EventFilterV1, EventTypeV1, EventV1, LandedDocV1, LandedV1, OutcomeOutputV1, OutcomeV1,
    };
    pub use crate::intent::IntentDocV1;
    pub use crate::interface::{
        InputKindV1, InputSourceV1, InputV1, InterfaceDocV1, InterfaceExtensionV1, InterfaceLandedV1, InterfaceReadV1,
        InterfaceSourcesV1, InterfaceSuggestionsV1, LandedOutputV1, OutputV1, ReadInputV1, INTERFACE_READ,
        INTERFACE_SETTLES_LATER, OUTPUT_KIND, OUTPUT_OPTIONAL,
    };
    pub use crate::interface::{
        IntentCheckV1, InterfaceIntentChecksV1, InterfaceKeywordsV1, InterfaceWitnessesV1, WitnessSourceV1,
    };
    pub use crate::literal::LiteralV1;
    pub use crate::pod::{PodBool, PodU16, PodU32, PodU64};
    pub use crate::post_condition::PostConditionV1;
    pub use crate::refs::{PoolRefV1, RangeV1, TableRefV1, ValueRefV1};
}

// The modules of this crate name the wire types from the root.
#[cfg(test)]
pub(crate) use implementation::{AccountSourceKind, SegmentSourceKind};
pub(crate) use wire::*;
