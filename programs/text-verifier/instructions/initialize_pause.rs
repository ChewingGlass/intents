use anchor_lang::prelude::*;
use intents_spec::chain::loader::{program_data_authority, LOADER};

use crate::verifier::state::{require_key, PauseV1, PAUSE_SEED};

const LOADER_ID: Address = Address::new_from_array(LOADER.0);

/// Only the upgrade authority creates the pause, so no one can claim it after deployment.
#[derive(Accounts)]
pub struct InitializePause {
    #[account(mut)]
    pub payer: Signer,
    pub upgrade: Nested<UpgradeAuthority>,
    #[account(init, payer = payer, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<PauseV1>,
    pub system_program: Program<System>,
}

/// The signer is the upgrade authority that the verifier's program data account stores.
#[derive(Accounts)]
pub struct UpgradeAuthority {
    #[account(address = stored_upgrade_authority(&program_data)? @ ProgramError::MissingRequiredSignature)]
    pub authority: Signer,
    #[account(
        address = program_data_address() @ ProgramError::InvalidAccountData,
        owner = LOADER_ID @ ProgramError::InvalidAccountData
    )]
    pub program_data: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct InitializePauseArgs {
    pub authority: Address,
    pub admin: Address,
}

impl InitializePauseArgs {
    pub fn check(&self) -> Result<()> {
        require_key(&self.authority)?;

        require_key(&self.admin)
    }
}

pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
    *ctx.accounts.pause = PauseV1::new(args.authority, args.admin);

    Ok(())
}

fn program_data_address() -> Address {
    anchor_lang::find_program_address(&[crate::ID.as_ref()], &LOADER_ID).0
}

fn stored_upgrade_authority(program_data: &UncheckedAccount) -> Result<Address> {
    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(ProgramError::InvalidAccountData)?;

    Ok(Address::new_from_array(*authority))
}
