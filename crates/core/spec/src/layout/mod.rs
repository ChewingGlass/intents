//! The runtime of `#[document]`: the typed references of a stored layout, the table
//! markers, the canonical layout check, the layout descriptor and the builder's writer.

mod canonical;
mod descriptor;
mod flags;
#[cfg(kani)]
mod proofs;
mod refs;
mod tables;
mod tagged;
#[cfg(not(target_os = "solana"))]
mod writer;

pub(crate) use canonical::follow;
#[cfg(not(target_os = "solana"))]
pub use descriptor::describe;
pub use descriptor::{FieldLayout, Form};
pub(crate) use flags::wire_flags;
pub use refs::{Index, Range, Reserved, Table, TableOf, Text};
pub use tables::*;
pub use tagged::{PayloadReader, PayloadWriter, WirePart};
#[cfg(not(target_os = "solana"))]
pub use writer::Overflow;
#[cfg(not(target_os = "solana"))]
pub(crate) use writer::Writer;
#[cfg(not(target_os = "solana"))]
pub use writer::{Buildable, Builder};
