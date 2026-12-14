use anchor_lang::prelude::*;
use sdp_intents_builder::loader::LOADER;

use super::initialize_config::{program_data_address, stored_upgrade_authority};
use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::CONFIG_SEED;

#[derive(Accounts)]
pub struct SetDefinitionPauseAdmin {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    pub upgrade_authority: Signer,
    #[account(
        address = program_data_address() @ RegistryError::NotUpgradeAuthority,
        owner = LOADER @ RegistryError::NotUpgradeAuthority,
        constraint = stored_upgrade_authority(&program_data)? == *upgrade_authority.address()
            @ RegistryError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
}

pub fn set_definition_pause_admin(ctx: &mut Context<SetDefinitionPauseAdmin>, pause_admin: Address) -> Result<()> {
    ctx.accounts.config.pause_admin = pause_admin;

    Ok(())
}
