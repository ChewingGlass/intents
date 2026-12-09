use anchor_lang::prelude::*;

use super::check_intent::{CheckArgs, CheckIntent};
use crate::verify;

/// The owner's signature: the owner kind, then the bytes. Only the module of the kind in
/// `sdp-intents-owner-schemes` reads the bytes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct OwnerSignatureArgs<'a> {
    pub kind: u8,
    pub bytes: &'a [u8],
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AuthorizeIntentArgs<'a> {
    pub check: CheckArgs<'a>,
    pub owner: Address,
    pub signature: OwnerSignatureArgs<'a>,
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
