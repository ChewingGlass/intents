use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

/// A change to the config by its admin.
#[derive(Accounts)]
pub struct ChangeConfig {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.admin @ RegistryError::WrongAuthority)]
    pub admin: Signer,
}

/// Separate instructions govern changes to the pause authority and pause admin.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ConfigChange {
    pub admin: Option<Address>,
    pub organizations_gated: Option<bool>,
}

pub fn set_config(ctx: &mut Context<ChangeConfig>, change: ConfigChange) -> Result<()> {
    let config = &mut ctx.accounts.config;

    if let Some(admin) = change.admin {
        config.admin = admin;
    }

    if let Some(gated) = change.organizations_gated {
        config.organizations_gated = PodBool::from(gated);
    }

    Ok(())
}
