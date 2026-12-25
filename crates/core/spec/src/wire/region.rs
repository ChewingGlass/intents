//! Bounds-checked reads of a document's bytes. Every read returns a reference into the bytes, and
//! fails with `SpecError` instead of panicking.

use bytemuck::Pod;

use crate::wire::pod::PodU32;
use crate::wire::Entry;

use crate::wire::{Table, Text};
use crate::SpecError;

/// The first `len` bytes of a field that a length byte bounds, such as a label. A byte past `len` must
/// be zero, so one value has one encoding. Otherwise the read fails with `BadCode`. The compare with
/// a zero array is one `memcmp`, and a loop over the bytes costs about 6 instructions for each byte.
pub(crate) fn length_prefixed<const N: usize>(stored: &[u8; N], len: u8) -> Result<&[u8], SpecError> {
    let (value, rest) = stored.split_at_checked(usize::from(len)).ok_or(SpecError::BadCode)?;

    match [0; N].get(..rest.len()) == Some(rest) {
        true => Ok(value),
        false => Err(SpecError::BadCode),
    }
}

/// `len` bytes of `bytes` from `offset`, or `OutOfBounds`.
#[inline]
pub(crate) fn bounded_slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], SpecError> {
    let end = offset.checked_add(len).ok_or(SpecError::OutOfBounds)?;

    bytes.get(offset..end).ok_or(SpecError::OutOfBounds)
}

#[derive(Clone, Copy)]
pub(crate) struct Region<'a> {
    bytes: &'a [u8],
}

impl<'a> Region<'a> {
    #[inline]
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    #[inline]
    pub(crate) fn slice(self, offset: usize, len: usize) -> Result<&'a [u8], SpecError> {
        bounded_slice(self.bytes, offset, len)
    }

    #[inline]
    pub(crate) fn fixed<T: Pod>(self, offset: usize) -> Result<&'a T, SpecError> {
        let bytes = self.slice(offset, core::mem::size_of::<T>()).map_err(|_| SpecError::Truncated)?;

        bytemuck::try_from_bytes(bytes).map_err(|_| SpecError::Truncated)
    }

    /// The entries of `table`, read as the entry type chooses.
    #[inline]
    pub(crate) fn table<T: Entry>(self, table: Table<T>) -> Result<&'a [T], SpecError> {
        let len = core::mem::size_of::<T>().checked_mul(usize::from(table.count())).ok_or(SpecError::OutOfBounds)?;
        let bytes = self.slice(usize::from(table.offset()), len)?;

        T::entries(bytes)
    }

    /// The items that end the bytes, from `start`. Their `u32` count is before them, as in an Anchor `Slab`.
    #[inline]
    pub(crate) fn counted_tail<T: Pod>(self, start: usize) -> Result<&'a [T], SpecError> {
        let count: &PodU32 = self.fixed(start.checked_sub(size_of::<PodU32>()).ok_or(SpecError::OutOfBounds)?)?;
        let tail = self.bytes.get(start..).ok_or(SpecError::Truncated)?;
        let items = bytemuck::try_cast_slice(tail).map_err(|_| SpecError::LengthMismatch)?;

        match u32::try_from(items.len()) == Ok(count.get()) {
            true => Ok(items),
            false => Err(SpecError::LengthMismatch),
        }
    }

    /// The bytes from `start` to the end, which a document's pool fills.
    #[inline]
    pub(crate) fn pool(self, start: usize) -> Result<Pool<'a>, SpecError> {
        let bytes = self.bytes.get(start..).ok_or(SpecError::OutOfBounds)?;

        Ok(Pool { bytes })
    }
}

/// The byte pool of one document. Entries name ranges of it with a `Text`. A reader that reads
/// texts in a loop binds the pool once, so the pool bounds are checked once.
#[derive(Clone, Copy)]
pub struct Pool<'a> {
    bytes: &'a [u8],
}

impl<'a> Pool<'a> {
    #[inline]
    pub fn text(self, text: Text) -> Result<&'a [u8], SpecError> {
        bounded_slice(self.bytes, usize::from(text.offset()), usize::from(text.len()))
    }

    pub(crate) fn len(self) -> usize {
        self.bytes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_reads_only_inside_the_bytes() {
        let region = Region::new(&[1, 2, 3, 4]);
        assert_eq!(region.table(Table::<u8>::new(1, 3)), Ok(&[2u8, 3, 4][..]));
        assert_eq!(region.table(Table::<u8>::new(1, 4)), Err(SpecError::OutOfBounds));
    }

    #[test]
    fn pool_ranges_start_at_the_pool() {
        let region = Region::new(&[9, 9, 5, 6, 7]);
        let pool = region.pool(2).unwrap();

        assert_eq!(pool.text(Text::new(1, 2)), Ok(&[6u8, 7][..]));
        assert!(pool.text(Text::new(2, 2)).is_err());
    }
}
