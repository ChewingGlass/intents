use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::index::{self, IndexAccount};
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

/// Pauses or unpauses one interface or implementation. The pause admin does both. The pause
/// authority only pauses, so a stolen hot key cannot end a pause. The instruction never calls
/// `begin_intent`, so it runs while any document is paused, the pause intents' own too.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_paused: bool)]
pub struct SetDefinitionPaused {
    #[account(seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(
        constraint = _paused || *pause_authority.address() == config.pause_admin @ RegistryError::NotPauseAdmin,
        constraint = [config.pause_authority, config.pause_admin].contains(pause_authority.address())
            @ RegistryError::NotPauseAuthority
    )]
    pub pause_authority: Signer,
    #[account(mut)]
    pub index: IndexAccount,
}

pub fn set_definition_paused(ctx: &mut Context<SetDefinitionPaused>, paused: bool) -> Result<()> {
    let mut view = *ctx.accounts.index.account();
    index::header_mut(&mut view)?.paused = PodBool::from(paused);

    Ok(())
}
