//! Lays out a document for a derived builder: the fixed part, then each table in the order that
//! the builder adds it. The pool follows. A value that does not fit its field stops the write.

use bytemuck::{bytes_of, cast_slice, NoUninit, Pod};

use super::refs::Table;
use crate::{DocumentHeaderV1, DocumentKind, PodU16, PoolRefV1};

/// A fixed part that `#[document]` derives a builder for.
pub trait Buildable {
    type Builder<'b>;
}

/// The builder of the fixed part `D`, which `#[document]` generates: one field for each declared
/// field of `D` but the header, the pool reference and the reserved bytes, and the pool's bytes.
/// Build a document with `Builder::<D> { .. }.build()`.
pub type Builder<'b, D> = <D as Buildable>::Builder<'b>;

/// A field that a value did not fit, such as `a table's count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow(pub &'static str);

/// Writes into the bytes before the pool. `end` is where the next table starts.
pub(crate) struct Writer<'h> {
    head: &'h mut [u8],
    end: usize,
}

impl<'h> Writer<'h> {
    pub(crate) fn new<Fixed: Pod>(head: &'h mut [u8]) -> Self {
        Self { head, end: core::mem::size_of::<Fixed>() }
    }

    /// Appends `entries`. `table` names the table, such as `the inputs table`, for a count that does
    /// not fit.
    pub(crate) fn table<T: NoUninit>(&mut self, entries: &[T], table: &'static str) -> Result<Table<T>, Overflow> {
        let offset = u16::try_from(self.end).map_err(|_| Overflow("a table offset"))?;
        let count = u8::try_from(entries.len()).map_err(|_| Overflow(table))?;
        let bytes: &[u8] = cast_slice(entries);
        let end = self.end.checked_add(bytes.len()).ok_or(Overflow("a table offset"))?;
        self.head.get_mut(self.end..end).ok_or(Overflow("the bytes before the pool"))?.copy_from_slice(bytes);
        self.end = end;

        Ok(Table::new(offset, count))
    }

    pub(crate) fn pool(&self, pool_len: usize) -> Result<PoolRefV1, Overflow> {
        let offset = u16::try_from(self.end).map_err(|_| Overflow("the pool's offset"))?;
        let len = u16::try_from(pool_len).map_err(|_| Overflow("the pool's length"))?;

        Ok(PoolRefV1 { offset: PodU16::new(offset), len: PodU16::new(len) })
    }

    pub(crate) fn header(&self, kind: DocumentKind, pool_len: usize) -> Result<DocumentHeaderV1, Overflow> {
        let document_len = self.end.checked_add(pool_len).ok_or(Overflow("the body's length"))?;

        DocumentHeaderV1::new(kind, document_len).map_err(|_| Overflow("the body's length"))
    }

    /// Writes the fixed part at the start. The tables must fill the rest of the head.
    pub(crate) fn finish<Fixed: Pod>(self, fixed: &Fixed) -> Result<(), Overflow> {
        if self.end != self.head.len() {
            return Err(Overflow("the bytes before the pool"));
        }

        let start = self.head.get_mut(..core::mem::size_of::<Fixed>()).ok_or(Overflow("the bytes before the pool"))?;
        start.copy_from_slice(bytes_of(fixed));

        Ok(())
    }
}
