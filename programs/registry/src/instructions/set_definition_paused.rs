use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::index::{self, IndexAccount};
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

/// The definition pause authority pauses or unpauses one interface or implementation. It never
/// calls `begin_intent`, so it runs while any document is paused, the pause intents' own too.
#[derive(Accounts)]
pub struct SetDefinitionPaused {
    #[account(seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.pause_authority @ RegistryError::NotPauseAuthority)]
    pub pause_authority: Signer,
    #[account(mut)]
    pub index: IndexAccount,
}

pub fn set_definition_paused(ctx: &mut Context<SetDefinitionPaused>, paused: bool) -> Result<()> {
    let mut view = *ctx.accounts.index.account();
    index::header_mut(&mut view)?.paused = PodBool::from(paused);

    Ok(())
}
