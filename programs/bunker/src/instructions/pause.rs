use anchor_lang::prelude::*;
use sdp_intents_spec::loader::program_data_authority;

use crate::state::{BunkerPauseV2, Pause, PAUSE_SEED};
use crate::BunkerError;

const LOADER: Address = Address::new_from_array(sdp_intents_spec::loader::LOADER.0);

/// Only the program's upgrade authority creates the pause, once, so no one can take its address
/// first. It starts unpaused.
#[derive(Accounts)]
pub struct InitializePause {
    #[account(mut)]
    pub payer: Signer,
    pub upgrade_authority: Signer,
    #[account(
        address = program_data_address() @ BunkerError::NotUpgradeAuthority,
        owner = LOADER @ BunkerError::NotUpgradeAuthority,
        constraint = is_upgrade_authority(&program_data, &upgrade_authority)?
            @ BunkerError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
    #[account(init, payer = payer, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<BunkerPauseV2>,
    pub system_program: Program<System>,
}

/// The pause authority can stop execution for one day or resume it.
#[derive(Accounts)]
pub struct ChangePause {
    #[account(mut, seeds = [PAUSE_SEED], bump, owner = crate::ID,
        constraint = Pause::read(&pause.try_borrow()?)?.authority() == pause_authority.address()
            @ BunkerError::NotPauseAuthority)]
    pub pause: UncheckedAccount,
    #[account(mut)]
    pub pause_authority: Signer,
    pub system_program: Program<System>,
}

/// The upgrade authority may replace the pause authority and resume execution at once.
#[derive(Accounts)]
pub struct SetPauseAuthority {
    #[account(mut, seeds = [PAUSE_SEED], bump, owner = crate::ID)]
    pub pause: UncheckedAccount,
    #[account(mut)]
    pub upgrade_authority: Signer,
    #[account(
        address = program_data_address() @ BunkerError::NotUpgradeAuthority,
        owner = LOADER @ BunkerError::NotUpgradeAuthority,
        constraint = is_upgrade_authority(&program_data, &upgrade_authority)?
            @ BunkerError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
    pub system_program: Program<System>,
}

impl InitializePause {
    pub fn handler(ctx: &mut Context<Self>, pause_authority: Address) -> Result<()> {
        *ctx.accounts.pause = BunkerPauseV2::inactive(pause_authority);

        Ok(())
    }
}

impl ChangePause {
    pub fn set_paused(ctx: &mut Context<Self>, paused: bool) -> Result<()> {
        let authority = *ctx.accounts.pause_authority.address();
        let state = match paused {
            true => BunkerPauseV2::started(authority)?,
            false => BunkerPauseV2::inactive(authority),
        };

        state.write(&ctx.accounts.pause, &ctx.accounts.pause_authority)
    }
}

impl SetPauseAuthority {
    pub fn handler(ctx: &mut Context<Self>, pause_authority: Address) -> Result<()> {
        BunkerPauseV2::inactive(pause_authority).write(&ctx.accounts.pause, &ctx.accounts.upgrade_authority)
    }
}

fn program_data_address() -> Address {
    anchor_lang::find_program_address(&[crate::ID.as_ref()], &LOADER).0
}

fn is_upgrade_authority(program_data: &UncheckedAccount, signer: &Signer) -> Result<bool> {
    Ok(program_data_authority(&program_data.try_borrow()?) == Some(&signer.address().to_bytes()))
}
