use anchor_lang::prelude::*;

use crate::verifier::state::{PauseV1, PAUSE_SEED};

/// The pause authority sets or clears the pause.
#[derive(Accounts)]
pub struct SetPaused {
    #[account(mut, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<PauseV1>,
    #[account(address = pause.authority @ ProgramError::MissingRequiredSignature)]
    pub authority: Signer,
}

pub fn set_paused(ctx: &mut Context<SetPaused>, paused: bool) -> Result<()> {
    ctx.accounts.pause.paused = PodBool::from(paused);

    Ok(())
}
