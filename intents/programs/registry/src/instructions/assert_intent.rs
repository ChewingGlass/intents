use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::snapshot::SnapshotAccount;
use crate::verify;

/// Evaluates the guards that `verify_intent` or a check wrote before the span, and closes the
/// snapshot to its payer. The remaining accounts are the guarded accounts.
#[derive(Accounts)]
pub struct AssertIntent {
    #[account(mut, address = snapshot.payer()? @ RegistryError::WrongAccount)]
    pub payer: UncheckedAccount,
    #[account(mut)]
    pub snapshot: SnapshotAccount,
}

pub fn assert_intent(ctx: &mut Context<AssertIntent>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::assert_intent(ctx.accounts.payer.account(), &ctx.accounts.snapshot, &passed)
}
