//! The values that a document names: value types, literals, references into tables, account roles,
//! postconditions, and the checks that every reference names an entry that exists.

pub(crate) mod counts;
#[cfg(not(target_os = "solana"))]
pub(crate) mod input_checks;
pub(crate) mod input_schema;
pub(crate) mod literal;
pub mod message_coverage;
pub mod mint;
pub(crate) mod post_condition;
pub(crate) mod refs;
pub(crate) mod result_value;
pub(crate) mod role;
pub(crate) mod value_type;
