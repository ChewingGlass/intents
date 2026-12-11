use anchor_lang::prelude::*;
use sdp_intents_builder::loader::{program_data_authority, LOADER};

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

/// Only the program's upgrade authority creates the config, so no one can take it between the
/// deploy and its first use. Organizations start gated. The upgrade authority names the admin and
/// the definition pause authority, two separate keys.
#[derive(Accounts)]
pub struct InitializeConfig {
    #[account(mut)]
    pub payer: Signer,
    pub upgrade_authority: Signer,
    #[account(
        address = program_data_address() @ RegistryError::NotUpgradeAuthority,
        owner = LOADER @ RegistryError::NotUpgradeAuthority,
        constraint = stored_upgrade_authority(&program_data)? == *upgrade_authority.address()
            @ RegistryError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
    #[account(init, payer = payer, seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct InitializeConfigArgs {
    pub admin: Address,
    pub pause_authority: Address,
}

pub fn initialize_config(ctx: &mut Context<InitializeConfig>, args: InitializeConfigArgs) -> Result<()> {
    let config = &mut ctx.accounts.config;
    config.admin = args.admin;
    config.organizations_gated = PodBool::from(true);
    config.pause_authority = args.pause_authority;

    Ok(())
}

fn program_data_address() -> Address {
    anchor_lang::find_program_address(&[crate::ID.as_ref()], &LOADER).0
}

/// The upgrade authority in the registry's program data. A program with no upgrade authority
/// has none, so its config cannot be created.
fn stored_upgrade_authority(program_data: &UncheckedAccount) -> Result<Address> {
    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(RegistryError::NotUpgradeAuthority)?;

    Ok(Address::new_from_array(*authority))
}
