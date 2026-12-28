use anchor_lang::prelude::*;

use crate::error::GuardError;
use crate::state::{counter_identity, counter_state_mut, Counter, RegistryScope};

/// The scope authority cancels a scheduled intent digest of a wallet under the scope.
#[derive(Accounts)]
pub struct Cancel {
    #[account(address = scope.authority() @ GuardError::NotScopeAuthority)]
    pub authority: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: RegistryScope,
    #[account(mut)]
    pub counter: Counter,
}

/// Refuses the zero digest, which marks a free slot.
pub fn require_digest(digest: &[u8; 32]) -> Result<()> {
    require!(*digest != [0; 32], GuardError::BadSchedule);

    Ok(())
}

#[access_control(require_digest(&digest))]
pub fn cancel(ctx: &mut Context<Cancel>, digest: [u8; 32]) -> Result<()> {
    let mut state = counter_state_mut(&mut ctx.accounts.counter)?;
    let mut parts = state.parts().map_err(|_| GuardError::WrongVersion)?;

    crate::state::cancel(&mut parts, &digest)
}
