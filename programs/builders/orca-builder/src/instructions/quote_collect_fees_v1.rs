//! `quote_collect_fees_v1`: the fees that a position owes now, for the `liquidity.collect.quote`
//! read. It builds no instructions. Fees only grow until a collect, so `build_collect_fees_v1` pays
//! at least these.

use anchor_lang::prelude::*;
use intents_builder::Build;

use crate::instructions::ReadPositionV1;
use crate::observed::{observe, tick};
use crate::refusal::{finish, Stop};

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct QuoteCollectFeesV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadPositionV1>, args: QuoteCollectFeesV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadPositionV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(quote(&mut build, &ctx.accounts), build)
}

/// The outputs are the fees of A and B, then both mints.
fn quote(build: &mut Build<'_>, accounts: &ReadPositionV1) -> core::result::Result<(), Stop> {
    let observed = observe(build, accounts)?;
    let ticked = tick(build, &observed)?;

    let [token_a, token_b] = observed.tokens();

    build.output(&ticked.fees.a.to_le_bytes());
    build.output(&ticked.fees.b.to_le_bytes());
    build.output(token_a.as_ref());
    build.output(token_b.as_ref());

    Ok(())
}
