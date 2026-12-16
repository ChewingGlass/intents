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
//! Each document kind declares its stored layout in its module. [`wire`] holds what the layouts
//! share: the header, the typed references, the alignment-1 integers and the builder runtime.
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
pub mod limits;
mod literal;
pub mod loader;
pub mod message_coverage;
pub mod mint;
mod name;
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
pub mod wire;

#[cfg(test)]
mod test_support;

pub use account::{account_fixed, account_fixed_mut};
pub use address::Address;
pub use circuit::{Circuit, ProofSystem};
pub use error::SpecError;
#[cfg(not(target_os = "solana"))]
pub use implementation::{check_flow_guarantees, FlowDocuments, GuaranteeError, StepDocuments};
pub use implementation::{
    check_step_binding, key_fits_after_tag, kind_name_fits, AddressSource, Applies, AppliesKind, BindingError,
    CheckedInputs, ComputeNode, DeclaredFlowTier, DerivedStepIntent, Encoding, EventType, Implementation, LandedSource,
    NameAddress, RecipeKind, Segment, ShieldedEntry, ShieldedProtocol, StatedSigners, StepBinding, StepVersions,
    KEY_BYTES, MAX_DISCRIMINATOR_BYTES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES, MAX_TAG_BYTES, PATH_SEPARATOR,
    RECOVERY_BIT,
};
#[cfg(not(target_os = "solana"))]
pub use implementation::{BinaryNode, BinaryOp, EventLayout, LocatedField};
pub use input_schema::{InputField, InputSchema};
pub use intent::{Intent, IntentOptions};
pub use intents_spec_derive::{document, Entry};
#[cfg(not(target_os = "solana"))]
pub use interface::{
    bound_rank, check_keywords, display_verb, rank_faults, KeywordError, RankFault, RankFinding, RankedInput,
    MAX_KEYWORD_LEN,
};
pub use interface::{check_minor_successor, AmountUnit, CompatError, InputSource, Interface, Rank};
pub use name::{DocumentName, NameHasher};
pub use post_condition::{
    Allowance, Check, CheckKind, DelegateRule, Holding, Movement, PostCondition, PostConditionV1, Stater,
};
pub use refs::{InputRef, InputTable, Place, ValueRef};
pub use region::Pool;
pub use registry::{is_id_part, version_seeds, END_INTENT, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
pub use role::AccountRole;
pub use template::{PayerRole, Placeholder, Template, TemplatePart, TemplateScope};
pub use value_type::{BaseType, ValueType};
pub use wire::{Index, Range, Table, TableOf, Text};

pub use circuit::CircuitDoc;
pub use implementation::{
    AccountFlags, AccountKindV1, AccountV1, AppliesV1, AuthorityV1, ComputeNodeV1, Discriminator, DocumentRefV1,
    EventFieldV1, EventFilterV1, EventTypeV1, EventV1, FunderSlotV1, ImplementationDoc, ImplementationInputKindV1,
    ImplementationSourcedInputV1, InstructionV1, LandedV1, NameV1, OutcomeV1, OutputBindingV1, ReadBindingV1,
    SegmentV1, ShieldedV1, StatedSignersV1, StepInputV1, StepV1,
};
pub use intent::{IntentDoc, IntentFlags};
pub use interface::{
    Display, InputFlags, InputKindV1, InputOrOutput, InputV1, IntentCheckV1, InterfaceDoc, InterfaceFlags,
    InterfaceReadV1, LandedOutputV1, OutputFlags, OutputV1, ReadInputV1, SourcedInputV1, WitnessSourceV1,
};
pub use literal::LiteralV1;

pub(crate) use refs::{RangeV1, TableRefV1};
