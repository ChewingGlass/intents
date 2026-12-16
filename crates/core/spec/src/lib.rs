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
//! Start reading at a document kind. `interface/mod.rs`, `implementation/mod.rs`, `intent/mod.rs`
//! and `circuit/mod.rs` each hold the declaration of their kind's stored layout. The submodules of a
//! kind hold its entries and their checks.
//!
//! The other modules serve the kinds. [`values`] holds what an entry names, [`template`] the message
//! grammar, and [`wire`] what all stored layouts share. [`builder`] holds what a builder program
//! returns, [`invocation`] the arguments of a verifier, [`registry`] the registry's other accounts,
//! and [`chain`] the accounts of other programs. The design is in `packages/intents/DESIGN.md`,
//! sections 4.2 and 4.9.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(not(target_os = "solana"))]
extern crate alloc;

mod circuit;
mod implementation;
mod intent;
mod interface;

pub mod builder;
pub mod chain;
mod error;
pub mod invocation;
pub mod limits;
pub mod registry;
pub mod template;
pub mod values;
pub mod wire;

#[cfg(test)]
mod test_support;

pub use chain::account::{account_fixed, account_fixed_mut};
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
pub use intent::{Intent, IntentOptions};
pub use intents_spec_derive::{document, Entry};
#[cfg(not(target_os = "solana"))]
pub use interface::{
    bound_rank, check_keywords, display_verb, rank_faults, KeywordError, RankFault, RankFinding, RankedInput,
    MAX_KEYWORD_LEN,
};
pub use interface::{check_minor_successor, AmountUnit, CompatError, InputSource, Interface, Rank};
pub use registry::{is_id_part, version_seeds, END_INTENT, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
pub use template::{PayerRole, Placeholder, Template, TemplatePart, TemplateScope};
pub use values::input_schema::{InputField, InputSchema};
pub use values::post_condition::{
    Allowance, Check, CheckKind, DelegateRule, Holding, Movement, PostCondition, PostConditionV1, Stater,
};
pub use values::refs::{InputRef, InputTable, Place, ValueRef};
pub use values::role::AccountRole;
pub use values::value_type::{BaseType, ValueType};
pub use wire::address::Address;
pub use wire::name::{DocumentName, NameHasher};
pub use wire::region::Pool;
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
pub use values::literal::LiteralV1;
