//! The bytes of a call to the registry: the arguments of `execute` and `begin_intent`, the compact
//! invocation that a Vector verifier expands, and a cursor that reads a program's instruction data in
//! place.

mod account_refs;
mod compact;
#[cfg(test)]
mod compact_tests;
pub mod cursor;
pub mod execute_args;
mod passed_span;
pub mod verify_args;

pub use account_refs::{expand_references, reference_accounts};
pub use compact::{document_id, Invocation, VersionIds, VERSION_DOCUMENT_OFFSET};
pub use passed_span::{compact_passed_span, PassedSpan};
