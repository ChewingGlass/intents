use anchor_lang::prelude::*;

use crate::verifier::state::{PauseV1, PAUSE_SEED};

/// The admin names the pause authority.
#[derive(Accounts)]
pub struct SetPauseAuthority {
    #[account(mut, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<PauseV1>,
    #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
    pub admin: Signer,
}

pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, authority: Address) -> Result<()> {
    ctx.accounts.pause.authority = authority;

    Ok(())
}
