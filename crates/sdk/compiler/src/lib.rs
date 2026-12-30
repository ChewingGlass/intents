//! Compiles intent definitions and intents from JSON to their binary form, and lints them.
//!
//! A [`Catalog`] compiles each document and keeps it, so that a later document can name it. Compile
//! the interfaces first, then the implementations, then the intents. A compile returns the bytes, or
//! a [`diagnostic::Report`] with every finding in the file.
//!
//! ```
//! use intents_compiler::diagnostic::Report;
//! use intents_compiler::Catalog;
//! use intents_spec::Address;
//!
//! fn compile_intent(interface: &str, implementation: &str, intent: &str) -> Result<Vec<u8>, Report> {
//!     let mut catalog = Catalog::default().with_publisher("solana.org", Address([7; 32]));
//!     catalog.compile_interface(interface)?;
//!     catalog.compile_implementation(implementation)?;
//!     catalog.compile_intent(intent).map(|intent| intent.bytes)
//! }
//! # let compiled = compile_intent(
//! #     include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"),
//! #     include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json"),
//! #     include_str!("../../../../fixtures/intents/system-transfer.json"),
//! # );
//! # assert!(compiled.is_ok());
//! ```
//!
//! [`diagnostic::Report::render`] shows each finding with its file, line, column, and a caret under
//! the value, in the style of `rustc`. The compiler parses each document that it writes with the
//! view of `intents-spec`, so a document that compiles also parses onchain.

mod borsh;
mod called_programs;
mod catalog;
mod chained;
mod circuit;
mod decimal;
mod decompile;
mod defaults;
pub mod diagnostic;
mod encoding;
mod envelope;
mod id;
mod implementation;
mod intent;
mod interface;
mod limits;
mod plan;
mod post_condition;
mod program;
mod published;
mod read_inputs;
mod reader;
mod reference;
mod resolve;
mod restrictions;
mod scope;
mod spans;
mod suggest;
mod template;
mod ux;
mod value_type;
mod writer;

#[cfg(test)]
mod payment_tests;
#[cfg(test)]
mod test_support;

pub use borsh::borsh_from_json;
pub use called_programs::{unnamed_calls, UnnamedCall};
pub use catalog::{organization_folders, Catalog};
pub use circuit::CompiledCircuit;
pub use decimal::{
    bound_outputs, decimal_mints, mint_decimals, with_base_units, with_zero_amounts, BoundMint, BoundOutput,
    MintAccount, MintDecimals,
};
pub use decompile::{
    decompile_circuit, decompile_expression, decompile_implementation, decompile_intent,
    decompile_intent_without_nested, decompile_interface, DecompileError, IntentDocumentBytes, Organizations,
};
pub use encoding::Shape;
pub use id::{parse_version, Id, IdRange, Sha256Hasher};
pub use implementation::CompiledImplementation;
pub use intent::{version_address, CompiledIntent};
pub use interface::CompiledInterface;
pub use plan::{CompiledPlan, Delivery, PlanOutput, PlanPayers, DEFAULT_VALID_FOR_SECONDS};
pub use program::{
    idl_texts, resolve_interface_group, resolve_program, stubs, CompiledProgram, IdlTexts, Origin, ProgramText,
    ResolvedDocument, Stub, Stubs, STUB_PREFIX,
};
pub use published::PublishedError;
pub use restrictions::implementation_restrictions;
pub use scope::Field;
pub use spans::{Span, SpanIndex};
pub use ux::ux_findings;
