use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::definition_pause::{DefinitionPauseV1, DEFINITION_PAUSE_SEED};
use crate::state::CONFIG_SEED;

/// The registry admin names the definition pause authority, once. From then on only the pause
/// authority moves it (`set_definition_pause_authority`).
#[derive(Accounts)]
pub struct InitializeDefinitionPause {
    #[account(mut)]
    pub payer: Signer,
    #[account(seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.admin @ RegistryError::WrongAuthority)]
    pub admin: Signer,
    #[account(init, payer = payer, seeds = [DEFINITION_PAUSE_SEED], bump)]
    pub pause: Account<DefinitionPauseV1>,
    pub system_program: Program<System>,
}

pub fn initialize_definition_pause(
    ctx: &mut Context<InitializeDefinitionPause>,
    pause_authority: Address,
) -> Result<()> {
    ctx.accounts.pause.pause_authority = pause_authority;

    Ok(())
}
