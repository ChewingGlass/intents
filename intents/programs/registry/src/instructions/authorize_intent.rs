use anchor_lang::prelude::*;

use super::check_intent::{CheckArgs, CheckIntent};
use crate::verify;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AuthorizeIntentArgs<'a> {
    pub check: CheckArgs<'a>,
    pub owner: Address,
    pub signature: [u8; 64],
    pub suffix: &'a [u8],
    /// The off-chain message header around the text, or empty for the raw text.
    pub envelope: &'a [u8],
}

pub fn authorize_intent(ctx: &mut Context<CheckIntent>, args: AuthorizeIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::authorize_intent(&ctx.accounts, &passed, args, verify::UncheckedOutputs::Allowed)
}

/// `authorize_intent` that also refuses a witness whose intent output nothing checks when it runs.
pub fn authorize_checked_intent(ctx: &mut Context<CheckIntent>, args: AuthorizeIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::authorize_intent(&ctx.accounts, &passed, args, verify::UncheckedOutputs::Refused)
}
