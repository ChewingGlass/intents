use crate::state::config::RegistryConfigV1;
use crate::state::CONFIG_SEED;
use anchor_lang::prelude::*;

#[derive(Accounts)]
pub struct SetDefinitionPauseAdmin {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    pub upgrade: Nested<super::initialize_config::UpgradeAuthority>,
}

pub fn set_definition_pause_admin(ctx: &mut Context<SetDefinitionPauseAdmin>, pause_admin: Address) -> Result<()> {
    ctx.accounts.config.pause_admin = pause_admin;

    Ok(())
}
