//! The parts of `InitializePause` that do not name the program. `program!` stamps its accounts.

use anchor_lang::prelude::*;
use intents_spec::chain::loader::{program_data_authority, LOADER};

pub const LOADER_ID: Address = Address::new_from_array(LOADER.0);

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct InitializePauseArgs {
    pub authority: Address,
    pub admin: Address,
}

impl InitializePauseArgs {
    #[inline]
    pub fn check(&self) -> Result<()> {
        crate::state::require_key(&self.authority)?;

        crate::state::require_key(&self.admin)
    }
}

/// The program data account of `program`, which stores its upgrade authority.
#[inline]
pub fn program_data_address(program: &Address) -> Address {
    anchor_lang::find_program_address(&[program.as_ref()], &LOADER_ID).0
}

#[inline]
pub fn stored_upgrade_authority(program_data: &UncheckedAccount) -> Result<Address> {
    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(ProgramError::InvalidAccountData)?;

    Ok(Address::new_from_array(*authority))
}
