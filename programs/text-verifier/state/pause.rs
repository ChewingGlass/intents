//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which sets and clears the pause.

use anchor_lang::prelude::*;

pub const PAUSE_SEED: &[u8] = b"pause";
const VERSION: u8 = 1;

#[account]
pub struct PauseV1 {
    pub version: u8,
    pub paused: PodBool,
    pub authority: Address,
    pub admin: Address,
}

const _: () = assert!(core::mem::size_of::<PauseV1>() == 66);
const _: () = assert!(core::mem::align_of::<PauseV1>() == 1);
const _: () = assert!(core::mem::offset_of!(PauseV1, paused) == 1);
const _: () = assert!(core::mem::offset_of!(PauseV1, authority) == 2);
const _: () = assert!(core::mem::offset_of!(PauseV1, admin) == 34);

impl PauseV1 {
    pub fn new(authority: Address, admin: Address) -> Self {
        Self { version: VERSION, paused: PodBool::from(false), authority, admin }
    }

    /// Whether the verifier runs. A pause of another version is no pause of this program.
    pub fn running(&self) -> Result<bool> {
        require!(self.version == VERSION, ProgramError::InvalidAccountData);

        Ok(!self.paused.get())
    }
}

/// Refuses the zero address as a pause role, which no one could sign for.
pub fn require_key(key: &Address) -> Result<()> {
    require!(key != &Address::default(), ProgramError::InvalidArgument);

    Ok(())
}
