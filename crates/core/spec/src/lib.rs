//! The binary form of intents: interfaces, implementations, and intents.
//!
//! Read a document with its view. [`Interface::parse`], [`Implementation::parse`], and
//! [`Intent::parse`] validate the bytes once, then each accessor returns entries in place. An entry
//! decodes its variant on demand into a small `Copy` value, such as [`AddressSource`] or
//! [`Segment`]. Nothing allocates, so a program can read a document inside its 4 KB stack frame.
//! `parse` builds only off chain. A program calls `publishable` for a document that it publishes,
//! and `parse_without_hints` otherwise. Both skip what the client-hint tables hold (`DESIGN.md`, 4.9).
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
//! A program that calls one does not compile. A program build has no `alloc`, so code that
//! allocates on chain does not compile.
//!
//! The programs build without link-time optimization. A program can inline a function of this
//! crate only when the function is `#[inline]`, so the functions that the programs call most have
//! the attribute.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(any(test, not(target_os = "solana")))]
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
mod message_window;
pub mod publish;
pub mod registry;
pub mod template;
pub mod time;
pub mod values;
pub mod wire;

#[cfg(test)]
mod test_support;

pub use chain::account::{account_fixed, account_fixed_mut};
pub use circuit::{Circuit, ProofSystem};
pub use error::SpecError;
#[cfg(not(target_os = "solana"))]
pub use implementation::{is_https_url, BinaryNode, BinaryOp, Restrictions, StatedRestrictions};
pub use implementation::{
    key_fits_after_tag, kind_name_fits, AddressSource, Applies, AppliesKind, ComputeNode, Encoding, Fits,
    Implementation, InstructionCount, Measurement, NameAddress, RecipeKind, RecipeParts, Runs, Segment, ShieldedEntry,
    ShieldedProtocol, StatedSigners, Tier, KEY_BYTES, MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES, MAX_TAG_BYTES,
};
pub use intent::{Intent, IntentVersions, Versioned};
pub use intents_spec_derive::{document, Entry};
#[cfg(not(target_os = "solana"))]
pub use interface::{
    bound_rank, check_keywords, display_verb, rank_faults, InputLayout, InputMode, InterfaceLayout, KeywordError,
    RankFault, RankFinding, RankedInput, MAX_KEYWORD_LEN,
};
pub use interface::{check_minor_successor, AmountUnit, CompatError, Declared, InputSource, Interface, Rank};
#[cfg(not(target_os = "solana"))]
pub use message_window::CLOCK_SKEW_SECONDS;
pub use message_window::{
    MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS,
};
pub use publish::PublishError;
pub use registry::{is_id_part, version_seeds, EXECUTE, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
pub use template::{Placeholder, Template, TemplatePart};
pub use values::input_schema::{InputField, InputSchema};
pub use values::post_condition::{
    Allowance, Check, CheckKind, DelegateRule, Holding, Movement, PostCondition, PostConditionV1, Stater,
};
pub use values::refs::{AddressRef, AmountRef, ComputeSource, InputRef, InputTable, PayerRole, Place, ValueRef};
pub use values::role::AccountRole;
pub use values::value_type::{BaseType, ValueType};
pub use wire::address::Address;
pub use wire::name::{DocumentName, NameHasher};
pub use wire::region::Pool;
pub use wire::{Index, Range, Table, TableOf, Text};

pub use circuit::CircuitDoc;
pub use implementation::{
    AccountFlags, AccountKindV1, AccountV1, Answer, AppliesV1, AuthorityV1, ComputeNodeV1, CountryCodeV1,
    Discriminator, DocumentRefV1, ImplementationDoc, ImplementationInputKindV1, ImplementationSourcedInputV1,
    InstructionV1, MeasurementV1, NameV1, OutputAccountV1, ReadBindingV1, RestrictionsV1, ReviewDayV1, SegmentV1,
    ShieldedV1, StatedSignersV1, Statement, COUNTRIES,
};
pub use intent::IntentDoc;
pub use interface::{
    Display, InputFlags, InputKindV1, InputOrOutput, InputV1, InterfaceDoc, InterfaceFlags, InterfaceReadV1,
    MeasuredOutputV1, OutputFlags, OutputIntentSourceV1, OutputV1, ReadInputV1, SourcedInputV1,
};
pub use values::literal::LiteralV1;
