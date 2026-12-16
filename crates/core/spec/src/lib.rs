//! The binary form of intents: interfaces, implementations, and intents.
//!
//! Read a document with its view. [`Interface::parse`], [`Implementation::parse`], and
//! [`Intent::parse`] validate the bytes once, then each accessor returns entries in place. An entry
//! decodes its variant on demand into a small `Copy` value, such as [`AddressSource`] or
//! [`Segment`]. Nothing allocates, so a program can read a document inside its 4 KB stack frame.
//! `parse` builds only off chain. A program calls `parse_without_hints`, which skips what the
//! client-hint tables hold (`DESIGN.md`, 4.9).
//!
//! ```
//! use intents_spec::{AddressSource, Implementation, SpecError};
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
//! [`wire`] holds the stored layouts, which a writer such as `intents-compiler` lays out.
//! [`builder`] holds what a builder program returns. The design is in
//! `packages/intents/DESIGN.md`, sections 4.2 and 4.9.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(not(target_os = "solana"))]
extern crate alloc;

mod account;
mod address;
pub mod builder;
pub mod builder_pin;
mod circuit;
pub mod cluster;
mod code;
mod counts;
pub mod cursor;
mod document;
mod error;
mod implementation;
#[cfg(not(target_os = "solana"))]
mod input_checks;
mod input_schema;
mod intent;
mod interface;
pub mod labels;
pub mod layout;
pub mod limits;
mod literal;
pub mod loader;
pub mod message_coverage;
pub mod mint;
mod name;
mod payload;
mod pod;
mod post_condition;
mod refs;
mod region;
pub mod registry;
#[cfg(not(target_os = "solana"))]
mod repeat;
mod role;
pub mod scope;
pub mod scratch;
pub mod template;
pub mod text;
pub mod token;
pub mod unambiguous;
mod value_type;
pub mod vector_flow;
pub mod vector_identity;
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
    check_step_binding, key_fits_after_tag, kind_name_fits, AddressSource, AppliesKind, BindingError, DeclaredFlowTier,
    DerivedStepIntent, Encoding, Implementation, RecipeKind, Segment, ShieldedEntry, ShieldedProtocol, StatedSigners,
    StepBinding, StepVersions, EXTENSION_BYTES, KEY_BYTES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES, MAX_TAG_BYTES,
    PATH_SEPARATOR, RECOVERY_BIT,
};
#[cfg(not(target_os = "solana"))]
pub use implementation::{BinaryOp, ComputeNode, ComputeOp, EventLayout, EventTypeKind, LandedKind, LandedSource};
pub use input_schema::{InputField, InputSchema};
pub use intent::{Intent, IntentOptions};
pub use intents_spec_derive::{document, wire_enum};
#[cfg(not(target_os = "solana"))]
pub use interface::{
    bound_rank, check_keywords, display_verb, rank_faults, InputSource, KeywordError, RankFault, RankFinding,
    RankedInput, MAX_KEYWORD_LEN,
};
pub use interface::{check_minor_successor, AmountUnit, CompatError, Interface, Rank};
pub use layout::{Index, Range, Table, TableOf, Text};
pub use name::{DocumentName, NameHasher};
pub use post_condition::{Allowance, Check, CheckKind, DelegateRule, Holding, Movement, Stater};
pub use refs::{InputTable, Place, ValueRef, ValueSource};
pub use registry::{is_id_part, version_seeds, END_INTENT, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
pub use role::AccountRole;
pub use template::{Placeholder, Template, TemplatePart, TemplateScope};
pub use value_type::{BaseType, ValueType};

/// The stored layout of each document: the fixed parts, the entry types, and the integers they
/// hold. A view returns these entries in place. A writer, such as the compiler, lays them out.
pub mod wire {
    pub use crate::circuit::CircuitDocV1;
    pub use crate::document::{DocumentHeaderV1, DocumentIdV1, DocumentKind, SemverV1, MAGIC, SPEC_VERSION};
    pub use crate::implementation::{AccountKindV1, AuthorityV1, FunderSlotV1, StatedSignersV1};
    pub use crate::implementation::{
        AccountV1, AppliesV1, DocumentRefV1, ImplementationDocV1, InstructionV1, OutputBindingV1, SegmentV1,
        ShieldedV1, StepInputV1, StepV1,
    };
    pub use crate::implementation::{ComputeNodeV1, NameV1, ReadBindingV1};
    pub use crate::implementation::{EventFieldV1, EventFilterV1, EventTypeV1, EventV1, LandedV1, OutcomeV1};
    pub use crate::intent::IntentDocV1;
    #[cfg(not(target_os = "solana"))]
    pub use crate::interface::InterfaceBuilder;
    pub use crate::interface::{Display, DisplayV1, InputFlags, InterfaceFlags, OutputFlags};
    pub use crate::interface::{
        InputKindV1, InputSourceV1, InputV1, InterfaceDoc, InterfaceDocV1, InterfaceReadV1, LandedOutputV1, OutputV1,
        ReadInputV1, SourcedInputV1, OUTPUT_KIND,
    };
    pub use crate::interface::{IntentCheckV1, WitnessSourceV1};
    pub use crate::layout::{Index, Range, Table, Text};
    pub use crate::literal::LiteralV1;
    pub use crate::pod::{PodBool, PodU16, PodU32, PodU64};
    pub use crate::post_condition::PostConditionV1;
    pub use crate::refs::{PoolRefV1, ValueRefV1};
}

// The modules of this crate name the wire types from the root.
#[cfg(test)]
pub(crate) use implementation::{AccountSourceKind, SegmentSourceKind};
pub(crate) use refs::{RangeV1, TableRefV1};
pub(crate) use wire::*;
