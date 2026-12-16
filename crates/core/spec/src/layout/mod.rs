//! The typed references of a document's stored layout. Each one holds the same bytes as the raw
//! reference that it wraps, and its type names what it points at.

mod refs;
mod tables;

pub use refs::{Index, Range, Table, TableOf, Text};
pub use tables::*;
