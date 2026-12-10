use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::scratch::ScratchAccount;
use crate::verify;

/// Evaluates the guards that a begin call wrote before the span, and closes the scratch account to
/// its payer. The remaining accounts are the guarded accounts.
#[derive(Accounts)]
pub struct EndIntent {
    #[account(mut, address = scratch.payer()? @ RegistryError::WrongAccount)]
    pub payer: UncheckedAccount,
    #[account(mut)]
    pub scratch: ScratchAccount,
}

pub fn end_intent(ctx: &mut Context<EndIntent>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::end_intent(ctx.accounts.payer.account(), &ctx.accounts.scratch, &passed)
}
