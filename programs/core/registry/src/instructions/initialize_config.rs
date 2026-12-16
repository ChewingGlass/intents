use anchor_lang::prelude::*;
use intents_builder::loader::{program_data_authority, LOADER};

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

/// Only the upgrade authority creates the config, so no one can claim it after deployment.
/// Organizations start gated.
#[derive(Accounts)]
pub struct InitializeConfig {
    #[account(mut)]
    pub payer: Signer,
    pub upgrade: Nested<UpgradeAuthority>,
    #[account(init, payer = payer, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    pub system_program: Program<System>,
}

/// The signer is the upgrade authority that the registry's program data account stores.
#[derive(Accounts)]
pub struct UpgradeAuthority {
    #[account(address = stored_upgrade_authority(&program_data)? @ RegistryError::NotUpgradeAuthority)]
    pub authority: Signer,
    #[account(
        address = program_data_address() @ RegistryError::NotUpgradeAuthority,
        owner = LOADER @ RegistryError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct InitializeConfigArgs {
    pub admin: Address,
    pub pause_authority: Address,
    pub pause_admin: Address,
}

pub fn initialize_config(ctx: &mut Context<InitializeConfig>, args: InitializeConfigArgs) -> Result<()> {
    let config = &mut ctx.accounts.config;
    config.admin = args.admin;
    config.organizations_gated = PodBool::from(true);
    config.pause_authority = args.pause_authority;
    config.pause_admin = args.pause_admin;

    Ok(())
}

fn program_data_address() -> Address {
    anchor_lang::find_program_address(&[crate::ID.as_ref()], &LOADER).0
}

fn stored_upgrade_authority(program_data: &UncheckedAccount) -> Result<Address> {
    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(RegistryError::NotUpgradeAuthority)?;

    Ok(Address::new_from_array(*authority))
}
