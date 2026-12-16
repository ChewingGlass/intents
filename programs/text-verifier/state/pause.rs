//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which sets and clears the pause.

use anchor_lang::prelude::*;

pub const PAUSE_SEED: &[u8] = b"pause";
const VERSION: u8 = 1;
const RESERVED_LEN: usize = 6;

#[account]
pub struct PauseV1 {
    pub version: u8,
    pub paused: PodBool,
    pub authority: Address,
    pub admin: Address,
    pub reserved: [u8; RESERVED_LEN],
}

const _: () = assert!(core::mem::size_of::<PauseV1>() == 72);
const _: () = assert!(core::mem::align_of::<PauseV1>() == 1);
const _: () = assert!(core::mem::offset_of!(PauseV1, paused) == 1);
const _: () = assert!(core::mem::offset_of!(PauseV1, authority) == 2);
const _: () = assert!(core::mem::offset_of!(PauseV1, admin) == 34);
const _: () = assert!(core::mem::offset_of!(PauseV1, reserved) == 66);

impl PauseV1 {
    pub fn new(authority: Address, admin: Address) -> Self {
        Self { version: VERSION, paused: PodBool::from(false), authority, admin, reserved: [0; RESERVED_LEN] }
    }

    /// Whether the verifier runs. A pause of another version, or with reserved bytes that are not
    /// zero, is no pause of this program.
    pub fn running(&self) -> Result<bool> {
        require!(self.version == VERSION && self.reserved == [0; RESERVED_LEN], ProgramError::InvalidAccountData);

        Ok(!self.paused.get())
    }
}

/// Refuses the zero address as a pause role, which no one could sign for.
pub fn require_key(key: &Address) -> Result<()> {
    require!(key != &Address::default(), ProgramError::InvalidArgument);

    Ok(())
}
