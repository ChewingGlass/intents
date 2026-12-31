//! What every stored layout shares: the document header, the alignment-1 integers, and the runtime
//! of `#[document]`. That runtime holds the typed references of a stored layout, the table markers,
//! the canonical layout check, the layout descriptor and the builder's writer.

pub(crate) mod address;
mod canonical;
mod checked;
pub(crate) mod code;
mod descriptor;
pub(crate) mod document;
mod entry;
mod flags;
mod index_set;
#[cfg(test)]
mod layouts;
pub(crate) mod name;
pub(crate) mod pod;
#[cfg(kani)]
mod proofs;
pub(crate) mod refs;
pub(crate) mod region;
#[cfg(not(target_os = "solana"))]
pub(crate) mod repeat;
#[allow(unsafe_code, reason = "the audited Pod impls of `Table<T>` and `Checked<E, N>`")]
mod table_pod;
mod tables;
mod writer;
mod zero;

pub use document::{
    split_table, CheckedPart, DocumentHeaderV1, DocumentIdV1, DocumentKind, DocumentMut, DocumentView, FixedPart,
    NamedPart, RecipePart, SemverV1, SplitTable, StoredPart, MAGIC, SPEC_VERSION,
};
pub use pod::{PodBool, PodU16, PodU32, PodU64};

pub(crate) use canonical::follow;
pub use checked::Checked;
#[cfg(not(target_os = "solana"))]
pub use descriptor::describe;
pub use descriptor::{FieldLayout, Form};
pub use entry::{text_offset, Entry, EntryField, TEXT_ALIGN};
pub(crate) use flags::wire_flags;
pub use index_set::IndexSet;
#[cfg(not(target_os = "solana"))]
pub use name::id_text;
pub use refs::{Index, Range, RangeV1, Reserved, Table, TableOf, TableRefV1, Text, TextRefV1};
pub use tables::*;
pub(crate) use writer::Writer;
pub use writer::{Buildable, Builder, Overflow};
pub use zero::{Zero, Zero1, Zero10, Zero2, Zero3, Zero4, Zero5, Zero6, Zero7, Zero9};
