//! `Checked<E, N>`: the `N` stored bytes of an enum `E` that only some bit patterns are. An entry
//! that holds one stays Pod, so its table is a plain cast, and `get` checks only this field.

use core::marker::PhantomData;

use bytemuck::{CheckedBitPattern, NoUninit, Zeroable};

use crate::SpecError;

#[repr(transparent)]
#[derive(Zeroable)]
#[zeroable(bound = "")]
pub struct Checked<E, const N: usize> {
    bytes: [u8; N],
    kind: PhantomData<E>,
}

impl<E: CheckedBitPattern + NoUninit, const N: usize> Checked<E, N> {
    const SIZE_FITS: () = assert!(core::mem::size_of::<E>() == N, "N is not the size of E");

    pub fn new(value: E) -> Self {
        let () = Self::SIZE_FITS;
        let mut bytes = [0; N];
        bytes.copy_from_slice(bytemuck::bytes_of(&value));

        Self { bytes, kind: PhantomData }
    }

    /// The stored bytes, which need not be an `E`.
    pub fn from_bytes(bytes: [u8; N]) -> Self {
        Self { bytes, kind: PhantomData }
    }

    pub fn to_bytes(&self) -> [u8; N] {
        self.bytes
    }

    /// The value, or `BadCode` when the bytes are not an `E`.
    pub fn get(&self) -> Result<E, SpecError> {
        let () = Self::SIZE_FITS;

        bytemuck::checked::try_from_bytes::<E>(&self.bytes).copied().map_err(|_| SpecError::BadCode)
    }
}

impl<E: CheckedBitPattern + NoUninit, const N: usize> From<E> for Checked<E, N> {
    fn from(value: E) -> Self {
        Self::new(value)
    }
}

impl<E, const N: usize> Clone for Checked<E, N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, const N: usize> Copy for Checked<E, N> {}

impl<E, const N: usize> PartialEq for Checked<E, N> {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl<E, const N: usize> Eq for Checked<E, N> {}

/// The order of the stored bytes, so that an account can sort its entries without a decode.
impl<E, const N: usize> Ord for Checked<E, N> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.bytes.cmp(&other.bytes)
    }
}

impl<E, const N: usize> PartialOrd for Checked<E, N> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Zero bytes, as a zero raw code was before. They need not be an `E`, so `get` can refuse them.
impl<E, const N: usize> Default for Checked<E, N> {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl<E: CheckedBitPattern + NoUninit + core::fmt::Debug, const N: usize> core::fmt::Debug for Checked<E, N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.get() {
            Ok(value) => value.fmt(f),
            Err(_) => f.debug_tuple("Checked").field(&self.bytes).finish(),
        }
    }
}
