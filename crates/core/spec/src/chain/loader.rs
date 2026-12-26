//! The upgradeable loader's account states: a buffer's variant and authority come before its
//! executable, a program's variant before its program data's address, and a program data's variant
//! and slot before its authority. Each program that checks an upgrade authority reads it here.

use crate::Address;

/// `BPFLoaderUpgradeab1e11111111111111111111111`.
pub const LOADER: Address = Address([
    2, 168, 246, 145, 78, 136, 161, 176, 226, 16, 21, 62, 247, 99, 174, 43, 0, 194, 185, 61, 22, 193, 36, 210, 192, 83,
    122, 16, 4, 128, 0, 0,
]);

pub const BUFFER: u32 = 1;
pub const PROGRAM: u32 = 2;
pub const PROGRAM_DATA: u32 = 3;
pub const BUFFER_HEADER: usize = 4 + 1 + 32;
const SLOT_LEN: usize = 8;
const PROGRAM_DATA_HEADER: usize = 45;

/// The loader account's bytes after its `u32` variant, or `None` when the variant is not `expected`.
pub fn state(bytes: &[u8], expected: u32) -> Option<&[u8]> {
    let (variant, rest) = bytes.split_first_chunk::<4>()?;

    (u32::from_le_bytes(*variant) == expected).then_some(rest)
}

/// The authority that a buffer names, or `None` for another account or a buffer with none.
pub fn buffer_authority(bytes: &[u8]) -> Option<&[u8; 32]> {
    authority_of(state(bytes, BUFFER)?)
}

/// The upgrade authority that a program data names, or `None` for another account or a program
/// that is no longer upgradeable.
#[inline]
pub fn program_data_authority(bytes: &[u8]) -> Option<&[u8; 32]> {
    authority_of(state(bytes, PROGRAM_DATA)?.get(SLOT_LEN..)?)
}

/// The ProgramData address in a loader-v3 Program account.
pub fn program_data_address(bytes: &[u8]) -> Option<&[u8; 32]> {
    state(bytes, PROGRAM)?.try_into().ok()
}

pub fn program_data_slot(bytes: &[u8]) -> Option<u64> {
    bytes.get(..PROGRAM_DATA_HEADER)?;
    let (slot, authority) = state(bytes, PROGRAM_DATA)?.split_first_chunk::<8>()?;

    matches!(authority.first(), Some(0 | 1)).then_some(u64::from_le_bytes(*slot))
}

/// An `Option<Pubkey>` that is set.
fn authority_of(bytes: &[u8]) -> Option<&[u8; 32]> {
    let (tag, key) = bytes.split_first()?;

    (*tag == 1).then(|| key.first_chunk::<32>()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The variant, the deploy slot, `Some`, then the authority.
    fn program_data(tag: u8) -> [u8; 45] {
        let mut data = [7; 45];
        data[..4].copy_from_slice(&PROGRAM_DATA.to_le_bytes());
        data[12] = tag;

        data
    }

    #[test]
    fn a_program_data_names_its_authority_after_the_slot() {
        assert_eq!(program_data_authority(&program_data(1)), Some(&[7; 32]));
        assert_eq!(program_data_authority(&program_data(0)), None);
        assert_eq!(program_data_authority(&program_data(1)[..44]), None);
        assert_eq!(buffer_authority(&program_data(1)), None);
    }
}
