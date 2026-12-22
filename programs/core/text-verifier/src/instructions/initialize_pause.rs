//! The parts of `InitializePause` that do not name the program. `program!` stamps its accounts.

use anchor_lang::prelude::*;
use intents_spec::chain::loader::program_data_authority;

use crate::account::{Loaded, ProgramData};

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

#[inline]
pub fn stored_upgrade_authority(program_data: &Loaded<ProgramData>) -> Result<Address> {
    let data = program_data.data()?;
    let authority = program_data_authority(&data).ok_or(ProgramError::InvalidAccountData)?;

    Ok(Address::new_from_array(*authority))
}
