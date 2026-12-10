//! `quote_decrease_liquidity_v1`: the least that `build_decrease_liquidity_v1` pays for `share_bps`
//! of a position, for the `liquidity.remove.quote` read. It builds no instructions. The amounts are
//! those at the pool's price, less `slippage_bps`, so a price that moves within it still pays them.

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::Build;

use crate::observed::observe;
use crate::price::{amounts_for_liquidity, less_bps};
use crate::refusal::{finish, Refusal, Stop};
use crate::share::liquidity_share;

const MAX_BPS: u16 = 10_000;

/// The accounts of `orca.whirlpools.liquidity.remove.quote`, in its order.
#[derive(Accounts)]
pub struct QuoteDecreaseLiquidityV1 {
    pub position: UncheckedAccount,
    pub position_account: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct QuoteDecreaseLiquidityV1Args<'a> {
    pub share_bps: u16,
    pub slippage_bps: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(
    ctx: &mut Context<QuoteDecreaseLiquidityV1>,
    args: QuoteDecreaseLiquidityV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <QuoteDecreaseLiquidityV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let quoted = quote(&mut build, &ctx.accounts, args.share_bps, args.slippage_bps);

    finish(quoted, build)
}

/// The outputs are the least amounts of A and B, then both mints.
fn quote(
    build: &mut Build<'_>,
    accounts: &QuoteDecreaseLiquidityV1,
    share_bps: u16,
    slippage_bps: u16,
) -> core::result::Result<(), Stop> {
    if slippage_bps > MAX_BPS {
        return Err(Refusal::SlippageOutOfRange.into());
    }

    let Some(observed) = observe(build, accounts.position.account(), accounts.position_account.account())? else {
        return Ok(());
    };

    let liquidity = liquidity_share(observed.position.liquidity(), share_bps)?;

    if liquidity == 0 {
        return Err(Refusal::NothingToRemove.into());
    }

    let amounts = amounts_for_liquidity(observed.price(), observed.position.range(), liquidity)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let least = |amount: u64| less_bps(amount, slippage_bps).ok_or(ProgramError::ArithmeticOverflow);
    let [token_a, token_b] = observed.tokens();

    build.output(&least(amounts.a)?.to_le_bytes());
    build.output(&least(amounts.b)?.to_le_bytes());
    build.output(token_a.as_ref());
    build.output(token_b.as_ref());

    Ok(())
}
