#![cfg_attr(feature = "idl-build", expect(clippy::ptr_arg, reason = "Anchor writes the empty account IDL"))]

use anchor_lang::prelude::*;

use crate::verify;

/// Evaluates the guards that a check returned to the calling program. The remaining accounts are
/// the guarded accounts.
#[derive(Accounts)]
pub struct AssertGuards {}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AssertGuardsArgs<'a> {
    /// The guards as the check returned them (`sdp_intents_guards::Snapshot`).
    pub snapshot: &'a [u8],
}

pub fn assert_guards(ctx: &mut Context<AssertGuards>, args: AssertGuardsArgs<'_>) -> Result<()> {
    verify::assert_guards(args.snapshot, &ctx.remaining_accounts())
}
