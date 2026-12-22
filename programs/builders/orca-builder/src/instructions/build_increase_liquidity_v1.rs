//! `build_increase_liquidity_v1`: deposits at most `max_a` and `max_b` in a position that the owner
//! holds, with `increase_liquidity_by_token_amounts_v2`. The program buys the most liquidity that the
//! maximums allow at the live price.
//!
//! The build states the pool's price when the plan is made, and the deposit fails unless the live
//! price is within `slippage_bps` of it.

use anchor_lang::prelude::*;
use intents_builder::Build;
use pinocchio::error::ProgramError;

use crate::held::held_position;
use crate::instructions::ChangePositionV1;
use crate::liquidity::{check_holds, close_sides, increase_by_amounts_data, open_paying_side};
use crate::price::{liquidity_for_amounts, Amounts, DepositPriceQuote};
use crate::refusal::{finish, Refusal, Stop};
use crate::WHIRLPOOL_PROGRAM;

const MAX_BPS: u16 = 10_000;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildIncreaseLiquidityV1Args<'a> {
    pub max_a: u64,
    pub max_b: u64,
    pub slippage_bps: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ChangePositionV1>, args: BuildIncreaseLiquidityV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ChangePositionV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    let request = IncreaseRequest { max: Amounts { a: args.max_a, b: args.max_b }, slippage_bps: args.slippage_bps };

    finish(build_increase(&mut build, &ctx.accounts, &request), build)
}

struct IncreaseRequest {
    max: Amounts,
    slippage_bps: u16,
}

fn build_increase(
    build: &mut Build<'_>,
    accounts: &ChangePositionV1,
    request: &IncreaseRequest,
) -> core::result::Result<(), Stop> {
    if request.slippage_bps > MAX_BPS {
        return Err(Refusal::SlippageOutOfRange.into());
    }

    if request.max.a == 0 && request.max.b == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    let held = held_position(build, accounts)?;

    check_holds(&held.a, held.account_a, &held.owner, held.owner_lamports, request.max.a)?;
    check_holds(&held.b, held.account_b, &held.owner, held.owner_lamports, request.max.b)?;

    let quote = DepositPriceQuote::record(build, held.pool.sqrt_price())?;
    let price = quote.at_tick(held.pool.tick_current_index());

    if liquidity_for_amounts(price, held.position.range(), request.max).unwrap_or(0) == 0 {
        return Err(Refusal::AmountsTooSmall.into());
    }

    let bounds = quote.bounds(request.slippage_bps).ok_or(ProgramError::ArithmeticOverflow)?;

    open_paying_side(build, &held.a, request.max.a)?;
    open_paying_side(build, &held.b, request.max.b)?;

    let data = increase_by_amounts_data(request.max.a, request.max.b, bounds.min, bounds.max);
    build.instruction(&WHIRLPOOL_PROGRAM, &held.accounts().change_metas(), &data)?;

    Ok(close_sides(build, [&held.a, &held.b])?)
}
