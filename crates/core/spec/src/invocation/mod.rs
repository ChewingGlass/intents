//! The bytes of a call to the registry: the arguments of `execute`, and a cursor that reads a
//! program's instruction data in place.

mod account_refs;
pub mod cursor;
#[cfg(not(target_os = "solana"))]
pub mod direct_args;
#[cfg(not(target_os = "solana"))]
pub mod execute_args;

use alloc::vec::Vec;

use crate::SpecError;

pub use account_refs::{expand_references, reference_accounts};

fn count(len: usize) -> Result<[u8; 4], SpecError> {
    u32::try_from(len).map(u32::to_le_bytes).map_err(|_| SpecError::OutOfBounds)
}

/// Writes `bytes` as a borsh `Vec<u8>`.
pub(crate) fn write_vec(data: &mut Vec<u8>, bytes: &[u8]) -> Result<(), SpecError> {
    data.extend_from_slice(&count(bytes.len())?);
    data.extend_from_slice(bytes);

    Ok(())
}
