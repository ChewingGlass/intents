use anchor_lang::prelude::*;

use crate::instructions::StepArgs;
use crate::intent_args::LabelHints;
use crate::verify;

/// Holds no account. Every account is a remaining account, readonly, in the caller's order.
#[derive(Accounts)]
pub struct CheckDirect {}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct CheckDirectArgs<'a> {
    pub principal: Address,
    /// The address that the caller signs each call as.
    pub authority: Address,
    /// `IndexedInstructions` over the remaining accounts, with the roles that the caller runs.
    pub calls: &'a [u8],
    pub text: &'a [u8],
    /// Last, so that a caller appends the bytes that it received without decoding them.
    pub direct: DirectArgs<'a>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct DirectArgs<'a> {
    /// Positions index the remaining accounts. `supplied` is empty and `chained` is absent. The check ignores `rent_cap`.
    pub step: StepArgs<'a>,
    pub expires_at: u64,
    pub issued_at: u64,
    /// A System transfer of this amount from `authority` to a signer ends `calls`.
    pub relay_fee: Option<u64>,
    pub labels: Option<LabelHints<'a>>,
}

pub fn check_direct_v1(ctx: &mut Context<CheckDirect>, args: CheckDirectArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::check_direct(passed, &args)
}
