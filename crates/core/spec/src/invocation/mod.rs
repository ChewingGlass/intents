//! The bytes of a call to the registry: the arguments of `execute`, and a cursor that reads a
//! program's instruction data in place.

mod account_refs;
pub mod cursor;
pub mod execute_args;

pub use account_refs::{expand_references, reference_accounts};
