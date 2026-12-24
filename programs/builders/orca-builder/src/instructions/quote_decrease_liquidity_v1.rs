//! `quote_decrease_liquidity_v1`: the least that `build_decrease_liquidity_v1` pays for `share_bps`
//! of a position, for the `liquidity.remove.quote` read. It builds no instructions. The amounts are
//! those at the pool's price, less `slippage_bps`, so a price that moves within it still pays them.

use anchor_lang::prelude::*;
use intents_builder::Build;
use pinocchio::error::ProgramError;

use crate::bps::{liquidity_share, Bps};
use crate::instructions::ReadPositionV1;
use crate::observed::{observe, QuoteOutputs};
use crate::price::{amounts_for_liquidity, less_bps};
use crate::refusal::{finish, Refusal, Stop};

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct QuoteDecreaseLiquidityV1Args<'a> {
    pub share_bps: u16,
    pub slippage_bps: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadPositionV1>, args: QuoteDecreaseLiquidityV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let quoted = quote(&mut build, &ctx.accounts, args.share_bps, args.slippage_bps);

    finish(quoted, build)
}

fn quote(
    build: &mut Build<'_>,
    accounts: &ReadPositionV1,
    share_bps: u16,
    slippage_bps: u16,
) -> core::result::Result<(), Stop> {
    let slippage = Bps::slippage(slippage_bps)?;

    let observed = observe(build, accounts)?;

    let share = Bps::share(share_bps)?;
    let liquidity = liquidity_share(observed.position.liquidity(), share).ok_or(ProgramError::ArithmeticOverflow)?;

    if liquidity == 0 {
        return Err(Refusal::NothingToRemove.into());
    }

    let amounts = amounts_for_liquidity(observed.price(), observed.position.range(), liquidity)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let least = |amount: u64| less_bps(amount, slippage).ok_or(ProgramError::ArithmeticOverflow);
    let [token_a, token_b] = observed.tokens();

    Ok(build.outputs(&QuoteOutputs { min_a: least(amounts.a)?, min_b: least(amounts.b)?, token_a, token_b })?)
}
