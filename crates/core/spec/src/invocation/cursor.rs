//! A cursor that reads bytes in place, front to back, such as a program's instruction data. Every
//! read that runs past the end fails with the error that the caller gave, so each program keeps its
//! own error kind.

use bytemuck::Pod;

use crate::SpecError;

/// The bytes that are not read yet, and the error of a read that does not fit.
#[derive(Clone, Copy)]
pub struct ByteCursor<'a, E> {
    rest: &'a [u8],
    error: E,
}

impl<'a, E: Copy> ByteCursor<'a, E> {
    pub fn new(bytes: &'a [u8], error: E) -> Self {
        Self { rest: bytes, error }
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8], E> {
        let (taken, rest) = self.rest.split_at_checked(len).ok_or(self.error)?;
        self.rest = rest;

        Ok(taken)
    }

    pub fn skip(&mut self, len: usize) -> Result<(), E> {
        self.take(len).map(drop)
    }

    pub fn array<const N: usize>(&mut self) -> Result<&'a [u8; N], E> {
        let (array, rest) = self.rest.split_first_chunk::<N>().ok_or(self.error)?;
        self.rest = rest;

        Ok(array)
    }

    pub fn byte(&mut self) -> Result<u8, E> {
        self.array::<1>().map(|[byte]| *byte)
    }

    pub fn u16(&mut self) -> Result<u16, E> {
        self.array().map(|bytes| u16::from_le_bytes(*bytes))
    }

    pub fn u32(&mut self) -> Result<u32, E> {
        self.array().map(|bytes| u32::from_le_bytes(*bytes))
    }

    pub fn u64(&mut self) -> Result<u64, E> {
        self.array().map(|bytes| u64::from_le_bytes(*bytes))
    }

    /// A borsh `Vec<u8>`: a `u32` length, then the bytes.
    pub fn u32_vec(&mut self) -> Result<&'a [u8], E> {
        let len = usize::try_from(self.u32()?).map_err(|_| self.error)?;

        self.take(len)
    }

    /// A wincode byte vector with a `u16` length.
    pub fn u16_vec(&mut self) -> Result<&'a [u8], E> {
        let len = self.u16()?;

        self.take(usize::from(len))
    }

    /// Whether an `Option` holds a value: tag 1 holds one and tag 0 holds none. Any other tag fails.
    pub fn option_tag(&mut self) -> Result<bool, E> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(self.error),
        }
    }

    pub(crate) fn fixed<T: Pod>(&mut self) -> Result<&'a T, E> {
        bytemuck::try_from_bytes(self.take(size_of::<T>())?).map_err(|_| self.error)
    }

    pub(crate) fn entries<T: Pod>(&mut self, count: usize) -> Result<&'a [T], E> {
        let len = size_of::<T>().checked_mul(count).ok_or(self.error)?;

        bytemuck::try_cast_slice(self.take(len)?).map_err(|_| self.error)
    }

    pub fn rest(self) -> &'a [u8] {
        self.rest
    }
}

impl ByteCursor<'_, SpecError> {
    /// A layout ends where its last structure ends, so that one value has one encoding.
    pub(crate) fn finish(self) -> Result<(), SpecError> {
        self.rest.is_empty().then_some(()).ok_or(SpecError::LengthMismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Short;

    #[test]
    fn a_read_past_the_end_fails_with_the_callers_error() {
        let mut cursor = ByteCursor::new(&[2, 0, 0, 0, 7], Short);

        assert_eq!(cursor.u32_vec(), Err(Short));
        assert_eq!(ByteCursor::new(&[1, 0], Short).u32(), Err(Short));
        assert_eq!(ByteCursor::new(&[3, 0, 9, 8, 7], Short).u16_vec(), Ok(&[9u8, 8, 7][..]));
    }

    #[test]
    fn an_option_tag_other_than_zero_or_one_fails() {
        let tags: [&[u8]; 3] = [&[0], &[1], &[2]];
        let read = tags.map(|tag| ByteCursor::new(tag, Short).option_tag());

        assert_eq!(read, [Ok(false), Ok(true), Err(Short)]);
    }

    #[test]
    fn each_read_moves_past_its_bytes() {
        let mut cursor = ByteCursor::new(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], Short);

        assert_eq!(cursor.byte(), Ok(1));
        assert_eq!(cursor.u16(), Ok(0x0302));
        assert_eq!(cursor.u64(), Ok(u64::from_le_bytes([4, 5, 6, 7, 8, 9, 10, 11])));
        assert!(cursor.rest().is_empty());
    }
}
