use anchor_lang::prelude::*;

use crate::verifier::state::{PauseV1, PAUSE_SEED};

/// The upgrade authority names the admin, which recovers a lost admin key.
#[derive(Accounts)]
pub struct SetPauseAdmin {
    #[account(mut, seeds = [PAUSE_SEED], bump)]
    pub pause: Account<PauseV1>,
    pub upgrade: Nested<super::initialize_pause::UpgradeAuthority>,
}

pub fn set_pause_admin(ctx: &mut Context<SetPauseAdmin>, admin: Address) -> Result<()> {
    ctx.accounts.pause.admin = admin;

    Ok(())
}
