//! The runtime of `#[document]`: the typed references of a stored layout, the table
//! markers, the canonical layout check, the layout descriptor and the builder's writer.

mod canonical;
mod checked;
mod descriptor;
mod entry;
mod flags;
#[cfg(kani)]
mod proofs;
mod refs;
#[allow(unsafe_code, reason = "the audited Pod impls of `Table<T>` and `Checked<E, N>`")]
mod table_pod;
mod tables;
#[cfg(not(target_os = "solana"))]
mod writer;
mod zero;

pub(crate) use canonical::follow;
pub use checked::Checked;
#[cfg(not(target_os = "solana"))]
pub use descriptor::describe;
pub use descriptor::{FieldLayout, Form};
pub use entry::{Entry, EntryField};
pub(crate) use flags::wire_flags;
pub use refs::{Index, Range, Reserved, Table, TableOf, Text};
pub use tables::*;
#[cfg(not(target_os = "solana"))]
pub use writer::Overflow;
#[cfg(not(target_os = "solana"))]
pub(crate) use writer::Writer;
#[cfg(not(target_os = "solana"))]
pub use writer::{Buildable, Builder};
pub use zero::{Zero, Zero1, Zero10, Zero2, Zero3, Zero4, Zero5, Zero6, Zero7, Zero9};
