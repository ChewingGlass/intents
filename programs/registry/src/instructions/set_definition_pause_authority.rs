use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::CONFIG_SEED;

/// The definition pause authority hands its role to another key. It is the only change to the pause
/// authority.
#[derive(Accounts)]
pub struct SetDefinitionPauseAuthority {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.pause_authority @ RegistryError::NotPauseAuthority)]
    pub pause_authority: Signer,
}

pub fn set_definition_pause_authority(
    ctx: &mut Context<SetDefinitionPauseAuthority>,
    new_pause_authority: Address,
) -> Result<()> {
    ctx.accounts.config.pause_authority = new_pause_authority;

    Ok(())
}
