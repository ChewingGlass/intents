//! Lays out a document for a derived builder: the fixed part, then each table in the order that
//! the builder adds it, then the pool. A value that does not fit its field stops the build.

use alloc::vec::Vec;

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

pub(crate) struct Writer {
    bytes: Vec<u8>,
    fixed_len: usize,
}

impl Writer {
    pub(crate) fn new<Fixed: Pod>() -> Self {
        let fixed_len = core::mem::size_of::<Fixed>();

        Self { bytes: alloc::vec![0; fixed_len], fixed_len }
    }

    /// Appends `entries`. `table` names the table, such as `the inputs table`, for a count that does
    /// not fit.
    pub(crate) fn table<T: NoUninit>(&mut self, entries: &[T], table: &'static str) -> Result<Table<T>, Overflow> {
        let offset = u16::try_from(self.bytes.len()).map_err(|_| Overflow("a table offset"))?;
        let count = u8::try_from(entries.len()).map_err(|_| Overflow(table))?;
        self.bytes.extend_from_slice(cast_slice(entries));

        Ok(Table::new(offset, count))
    }

    pub(crate) fn pool(&mut self, pool: &[u8]) -> Result<PoolRefV1, Overflow> {
        let offset = u16::try_from(self.bytes.len()).map_err(|_| Overflow("the pool's offset"))?;
        let len = u16::try_from(pool.len()).map_err(|_| Overflow("the pool's length"))?;
        self.bytes.extend_from_slice(pool);

        Ok(PoolRefV1 { offset: PodU16::new(offset), len: PodU16::new(len) })
    }

    pub(crate) fn header(&self, kind: DocumentKind) -> Result<DocumentHeaderV1, Overflow> {
        DocumentHeaderV1::new(kind, self.bytes.len()).map_err(|_| Overflow("the body's length"))
    }

    /// Writes the fixed part over the zeros at the start.
    pub(crate) fn finish<Fixed: Pod>(mut self, fixed: &Fixed) -> Vec<u8> {
        if let Some(start) = self.bytes.get_mut(..self.fixed_len) {
            start.copy_from_slice(bytes_of(fixed));
        }

        self.bytes
    }
}
