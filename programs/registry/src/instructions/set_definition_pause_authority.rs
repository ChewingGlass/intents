use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::definition_pause::{DefinitionPauseV1, DEFINITION_PAUSE_SEED};

/// The definition pause authority hands its role to another key.
#[derive(Accounts)]
pub struct SetDefinitionPauseAuthority {
    #[account(mut, seeds = [DEFINITION_PAUSE_SEED], bump)]
    pub pause: Account<DefinitionPauseV1>,
    #[account(address = pause.pause_authority @ RegistryError::NotPauseAuthority)]
    pub pause_authority: Signer,
}

pub fn set_definition_pause_authority(
    ctx: &mut Context<SetDefinitionPauseAuthority>,
    new_pause_authority: Address,
) -> Result<()> {
    ctx.accounts.pause.pause_authority = new_pause_authority;

    Ok(())
}
