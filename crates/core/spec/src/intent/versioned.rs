//! A value that names the documents of an intent by their version accounts: the value of a stated
//! intent input, and the stored `execute` that a read returns. The intent does not name its
//! documents itself, so such a value carries their addresses.
//!
//! allow-verbose: a client and a builder write these bytes, and the registry reads them. The value
//! is the interface version's address, the implementation version's address, then the bytes: an
//! intent document, or the instruction data of an `execute`.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;

use bytemuck::{Pod, Zeroable};

use crate::{Address, SpecError};

/// The version accounts of an intent's interface and implementation. A version account sits at
/// the address of its document's id, so the address names the exact version.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct IntentVersions {
    pub interface: Address,
    pub implementation: Address,
}

const _: () = assert!(core::mem::size_of::<IntentVersions>() == 64);

/// Two version accounts, then the bytes that run with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Versioned<'a> {
    pub versions: IntentVersions,
    pub bytes: &'a [u8],
}

impl<'a> Versioned<'a> {
    pub fn parse(value: &'a [u8]) -> Result<Self, SpecError> {
        let (versions, bytes) = value.split_first_chunk::<64>().ok_or(SpecError::Truncated)?;

        Ok(Self { versions: *bytemuck::from_bytes(versions), bytes })
    }

    /// The version accounts, then the bytes.
    pub fn parts(&self) -> [&[u8]; 2] {
        [bytemuck::bytes_of(&self.versions), self.bytes]
    }

    #[cfg(not(target_os = "solana"))]
    pub fn to_vec(&self) -> Vec<u8> {
        self.parts().concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_versions_come_first() {
        let versions = IntentVersions { interface: Address([1; 32]), implementation: Address([2; 32]) };
        let bytes = Versioned { versions, bytes: &[9, 8] }.to_vec();

        assert_eq!(bytes[..32], [1; 32]);
        assert_eq!(bytes[32..64], [2; 32]);
        assert_eq!(Versioned::parse(&bytes), Ok(Versioned { versions, bytes: &[9, 8] }));
    }

    #[test]
    fn refuses_a_value_without_both_versions() {
        assert_eq!(Versioned::parse(&[0; 63]), Err(SpecError::Truncated));
    }
}
