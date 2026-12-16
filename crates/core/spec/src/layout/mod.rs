//! The runtime of `#[derive(Document)]`: the typed references of a stored layout, the table
//! markers, the canonical layout check, the layout descriptor and the builder's writer.

mod canonical;
mod descriptor;
#[cfg(kani)]
mod proofs;
mod refs;
mod tables;
#[cfg(not(target_os = "solana"))]
mod writer;

pub(crate) use canonical::follow;
#[cfg(not(target_os = "solana"))]
pub use descriptor::describe;
pub use descriptor::{FieldLayout, Form};
pub use refs::{Index, Range, Table, TableOf, Text};
pub use tables::*;
#[cfg(not(target_os = "solana"))]
pub use writer::Overflow;
#[cfg(not(target_os = "solana"))]
pub(crate) use writer::Writer;

/// The markers of the interface's tables, which its declaration derives.
pub use crate::interface::table as interface;
