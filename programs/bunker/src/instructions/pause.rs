use anchor_lang::prelude::*;
use sdp_intents_spec::loader::program_data_authority;

use crate::state::{BunkerPauseV1, PAUSE_SEED};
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
    pub pause: Account<BunkerPauseV1>,
    pub system_program: Program<System>,
}

/// The pause authority stops execution or resumes it. It runs while paused, because it never calls
/// `execute`.
#[derive(Accounts)]
pub struct ChangePause {
    #[account(mut, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<BunkerPauseV1>,
    #[account(address = pause.pause_authority @ BunkerError::NotPauseAuthority)]
    pub pause_authority: Signer,
}

/// The upgrade authority may replace the pause authority and resume execution at once.
#[derive(Accounts)]
pub struct SetPauseAuthority {
    #[account(mut, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<BunkerPauseV1>,
    pub upgrade_authority: Signer,
    #[account(
        address = program_data_address() @ BunkerError::NotUpgradeAuthority,
        owner = LOADER @ BunkerError::NotUpgradeAuthority,
        constraint = is_upgrade_authority(&program_data, &upgrade_authority)?
            @ BunkerError::NotUpgradeAuthority
    )]
    pub program_data: UncheckedAccount,
}

impl InitializePause {
    pub fn handler(ctx: &mut Context<Self>, pause_authority: Address) -> Result<()> {
        ctx.accounts.pause.pause_authority = pause_authority;
        ctx.accounts.pause.paused = PodBool::from(false);

        Ok(())
    }
}

impl ChangePause {
    pub fn set_paused(ctx: &mut Context<Self>, paused: bool) -> Result<()> {
        ctx.accounts.pause.paused = PodBool::from(paused);

        Ok(())
    }
}

impl SetPauseAuthority {
    pub fn handler(ctx: &mut Context<Self>, pause_authority: Address) -> Result<()> {
        ctx.accounts.pause.pause_authority = pause_authority;
        ctx.accounts.pause.paused = PodBool::from(false);

        Ok(())
    }
}

fn program_data_address() -> Address {
    anchor_lang::find_program_address(&[crate::ID.as_ref()], &LOADER).0
}

fn is_upgrade_authority(program_data: &UncheckedAccount, signer: &Signer) -> Result<bool> {
    Ok(program_data_authority(&program_data.try_borrow()?) == Some(&signer.address().to_bytes()))
}
