use anchor_lang::prelude::*;

use crate::state::{CounterV1, RegistryScope};

/// The scope authority cancels a scheduled intent digest of a wallet under the scope.
#[derive(Accounts)]
pub struct Cancel {
    #[account(address = scope.authority() @ ProgramError::MissingRequiredSignature)]
    pub authority: Signer,
    #[account(
        address = counter.scope_address() @ ProgramError::InvalidArgument,
        constraint = scope.is_valid() @ ProgramError::InvalidAccountData
    )]
    pub scope: RegistryScope,
    #[account(mut, constraint = counter.is_valid() @ ProgramError::InvalidAccountData)]
    pub counter: Account<CounterV1>,
}

/// Refuses the zero digest, which marks a free slot.
pub fn require_digest(digest: &[u8; 32]) -> Result<()> {
    require!(*digest != [0; 32], ProgramError::InvalidArgument);

    Ok(())
}

#[access_control(require_digest(&digest))]
pub fn cancel(ctx: &mut Context<Cancel>, digest: [u8; 32]) -> Result<()> {
    ctx.accounts.counter.cancel(&digest)
}
