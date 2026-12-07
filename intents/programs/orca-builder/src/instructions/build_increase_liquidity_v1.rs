//! `build_increase_liquidity_v1`: deposits at most `max_a` and `max_b` in a position that the owner
//! holds, with `increase_liquidity_by_token_amounts_v2`. The program buys the most liquidity that the
//! maximums allow at the live price.
//!
//! The build states the pool's price when the plan is made, and the deposit fails unless the live
//! price is within `slippage_bps` of it.

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::Build;

use crate::held::{held_position, HeldAccounts};
use crate::liquidity::{check_holds, close_sides, increase_by_amounts_data, open_paying_side};
use crate::price::{liquidity_for_amounts, sqrt_price_bounds, Amounts, PoolPrice};
use crate::refusal::{finish, Refusal, Stop};
use crate::WHIRLPOOL_PROGRAM;

const MAX_BPS: u16 = 10_000;

/// The accounts of `orca.whirlpools.liquidity.add`, in its order. The implementation derives the
/// position account from the position mint.
#[derive(Accounts)]
pub struct BuildIncreaseLiquidityV1 {
    pub owner: UncheckedAccount,
    pub position: UncheckedAccount,
    pub position_account: UncheckedAccount,
    pub token_a: UncheckedAccount,
    pub token_b: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildIncreaseLiquidityV1Args<'a> {
    pub max_a: u64,
    pub max_b: u64,
    pub slippage_bps: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(
    ctx: &mut Context<BuildIncreaseLiquidityV1>,
    args: BuildIncreaseLiquidityV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <BuildIncreaseLiquidityV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    #[allow(clippy::disallowed_methods, reason = "the owner's lamports pay for SOL that the build wraps")]
    let owner_lamports = ctx.accounts.owner.account().lamports();
    let accounts = HeldAccounts {
        owner: ctx.accounts.owner.account(),
        position: ctx.accounts.position.account(),
        position_account: ctx.accounts.position_account.account(),
        token_a: ctx.accounts.token_a.account(),
        token_b: ctx.accounts.token_b.account(),
    };
    let request = IncreaseRequest {
        max: Amounts { a: args.max_a, b: args.max_b },
        slippage_bps: args.slippage_bps,
        owner_lamports,
    };

    finish(build_increase(&mut build, &accounts, &request), build)
}

struct IncreaseRequest {
    max: Amounts,
    slippage_bps: u16,
    owner_lamports: u64,
}

fn build_increase(
    build: &mut Build<'_>,
    accounts: &HeldAccounts<'_>,
    request: &IncreaseRequest,
) -> core::result::Result<(), Stop> {
    if request.slippage_bps > MAX_BPS {
        return Err(Refusal::SlippageOutOfRange.into());
    }

    if request.max.a == 0 && request.max.b == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    let Some(held) = held_position(build, accounts)? else {
        return Ok(());
    };

    check_holds(&held.a, held.account_a, &held.owner, request.owner_lamports, request.max.a)?;
    check_holds(&held.b, held.account_b, &held.owner, request.owner_lamports, request.max.b)?;

    let sqrt_price = u128::from_le_bytes(build.stated(held.pool.sqrt_price().to_le_bytes())?);
    let price = PoolPrice { sqrt_price, tick_current: held.pool.tick_current_index() };

    if liquidity_for_amounts(price, held.position.range(), request.max).unwrap_or(0) == 0 {
        return Err(Refusal::AmountsTooSmall.into());
    }

    let bounds = sqrt_price_bounds(sqrt_price, request.slippage_bps).ok_or(ProgramError::ArithmeticOverflow)?;

    open_paying_side(build, &held.a, request.max.a)?;
    open_paying_side(build, &held.b, request.max.b)?;

    let data = increase_by_amounts_data(request.max.a, request.max.b, bounds.min, bounds.max);
    build.instruction(&WHIRLPOOL_PROGRAM, &held.accounts().change_metas(), &data)?;

    Ok(close_sides(build, [&held.a, &held.b])?)
}
