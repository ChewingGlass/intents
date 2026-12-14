use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::CONFIG_SEED;

#[derive(Accounts)]
pub struct SetDefinitionPauseAuthority {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.pause_admin @ RegistryError::NotPauseAdmin)]
    pub pause_admin: Signer,
}

pub fn set_definition_pause_authority(
    ctx: &mut Context<SetDefinitionPauseAuthority>,
    new_pause_authority: Address,
) -> Result<()> {
    ctx.accounts.config.pause_authority = new_pause_authority;

    Ok(())
}
