//! `build_open_position_v1`: opens a Whirlpool position at a new Token-2022 position mint with Orca's
//! metadata, and deposits at most `max_a` and `max_b` in it.
//!
//! - Round 1 reads the pool and both mints, and converts the typed prices to the range's ticks. It
//!   asks for the owner's token accounts and the two tick arrays of the range.
//! - Round 2 checks the balances, creates each tick array that does not exist, opens the position,
//!   and deposits with `increase_liquidity_by_token_amounts_v2`. The program buys the most liquidity
//!   that the maximums allow at the live price.
//!
//! The build states the pool's price when the plan is made, and the deposit fails unless the live
//! price is within `slippage_bps` of it. It also states which tick arrays it creates. A create is
//! idempotent, so an array that someone creates after the plan does not fail it.

use alloc::vec::Vec;
use core::num::NonZeroU16;

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::account::is_uninitialized;
use sdp_intents_builder::programs::{ASSOCIATED_TOKEN, SYSTEM, TOKEN_2022};
use sdp_intents_builder::{Build, BuildError, Meta};

use crate::liquidity::{
    check_holds, close_sides, increase_by_amounts_data, open_paying_side, pool_of, range_array_starts, side,
    tick_array_address, LiquidityAccounts, INITIALIZE_DYNAMIC_TICK_ARRAY, OPEN_POSITION_WITH_TOKEN_EXTENSIONS,
};
use crate::price::{
    liquidity_for_amounts, range_for_prices, sqrt_price_bounds, Amounts, PoolPrice, Price, RangeError, TickRange,
};
use crate::refusal::{finish, Refusal, Stop};
use crate::whirlpool::WhirlpoolHeadV1;
use crate::WHIRLPOOL_PROGRAM;

/// The update authority of the metadata of Orca's position mints, which the program checks.
const METADATA_UPDATE_AUTHORITY: Address = Address::from_str_const("3axbTs2z5GBy6usVbNVoqEgZMng3vZvMnAoX29BFfwhr");
const MAX_BPS: u16 = 10_000;

/// The accounts of `orca.whirlpools.liquidity.open`, in its order.
#[derive(Accounts)]
pub struct BuildOpenPositionV1 {
    pub owner: UncheckedAccount,
    pub position: UncheckedAccount,
    pub pool: UncheckedAccount,
    pub token_a: UncheckedAccount,
    pub token_b: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildOpenPositionV1Args<'a> {
    pub lower_price: u64,
    pub upper_price: u64,
    pub max_a: u64,
    pub max_b: u64,
    pub slippage_bps: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildOpenPositionV1>, args: BuildOpenPositionV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <BuildOpenPositionV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    #[allow(clippy::disallowed_methods, reason = "the owner's lamports pay for SOL that the build wraps")]
    let owner_lamports = ctx.accounts.owner.account().lamports();
    let request = OpenRequest {
        lower_price: args.lower_price,
        upper_price: args.upper_price,
        max: Amounts { a: args.max_a, b: args.max_b },
        slippage_bps: args.slippage_bps,
        owner_lamports,
    };

    finish(build_open(&mut build, &ctx.accounts, &request), build)
}

struct OpenRequest {
    lower_price: u64,
    upper_price: u64,
    max: Amounts,
    slippage_bps: u16,
    owner_lamports: u64,
}

fn build_open(
    build: &mut Build<'_>,
    accounts: &BuildOpenPositionV1,
    request: &OpenRequest,
) -> core::result::Result<(), Stop> {
    let owner = accounts.owner.address();
    let pool_address = accounts.pool.address();
    let position = accounts.position.address();

    if request.slippage_bps > MAX_BPS {
        return Err(Refusal::SlippageOutOfRange.into());
    }

    if request.max.a == 0 && request.max.b == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    if !is_uninitialized(accounts.position.account()) {
        return Err(Refusal::PositionExists.into());
    }

    let a = side(build, owner, accounts.token_a.account())?;
    let b = side(build, owner, accounts.token_b.account())?;
    let pool = pool_of(accounts.pool.account(), &a, &b)?;
    let range = range_of(&pool, a.decimals, request)?;
    let [lower_start, upper_start] = range_array_starts(range, pool.tick_spacing())?;
    let arrays =
        [tick_array_address(build, pool_address, lower_start)?, tick_array_address(build, pool_address, upper_start)?];

    let Some(read_accounts) = build.require_accounts(&[a.owner_account, b.owner_account, arrays[0], arrays[1]])? else {
        return Ok(());
    };
    let [account_a, account_b, lower_array, upper_array] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    check_holds(&a, account_a, owner, request.owner_lamports, request.max.a)?;
    check_holds(&b, account_b, owner, request.owner_lamports, request.max.b)?;

    let sqrt_price = u128::from_le_bytes(build.stated(pool.sqrt_price().to_le_bytes())?);
    let price = PoolPrice { sqrt_price, tick_current: pool.tick_current_index() };

    if liquidity_for_amounts(price, range, request.max).unwrap_or(0) == 0 {
        return Err(Refusal::AmountsTooSmall.into());
    }

    let bounds = sqrt_price_bounds(sqrt_price, request.slippage_bps).ok_or(ProgramError::ArithmeticOverflow)?;
    let missing = [is_uninitialized(lower_array), is_uninitialized(upper_array) && upper_start != lower_start];
    let [create_lower, create_upper] = build.stated(missing.map(u8::from))?;

    open_paying_side(build, &a, request.max.a)?;
    open_paying_side(build, &b, request.max.b)?;

    open_tick_arrays(build, pool_address, [create_lower, create_upper], [lower_start, upper_start], &arrays)?;

    let position_address = build.program_address(&[b"position", position.as_ref()], &WHIRLPOOL_PROGRAM)?;
    let position_token_account = build.associated_token_address(owner, position, &TOKEN_2022)?;
    open_position(
        build,
        &OpenedPosition {
            owner,
            pool: pool_address,
            position,
            position_address: &position_address,
            position_token_account: &position_token_account,
            range,
        },
    )?;

    let deposit = LiquidityAccounts {
        pool: pool_address,
        head: &pool,
        owner,
        position: &position_address,
        position_token_account: &position_token_account,
        a: &a,
        b: &b,
        arrays,
    };
    let data = increase_by_amounts_data(request.max.a, request.max.b, bounds.min, bounds.max);
    build.instruction(&WHIRLPOOL_PROGRAM, &deposit.change_metas(), &data)?;

    Ok(close_sides(build, [&a, &b])?)
}

fn open_tick_arrays(
    build: &mut Build<'_>,
    pool: &Address,
    creates: [u8; 2],
    starts: [i32; 2],
    arrays: &[Address; 2],
) -> core::result::Result<(), BuildError> {
    for ((create, start), array) in creates.into_iter().zip(starts).zip(arrays) {
        if create == 1 {
            initialize_tick_array(build, pool, array, start)?;
        }
    }

    Ok(())
}

fn range_of(pool: &WhirlpoolHeadV1, decimals_a: u8, request: &OpenRequest) -> core::result::Result<TickRange, Stop> {
    let spacing = NonZeroU16::new(pool.tick_spacing()).ok_or(ProgramError::InvalidAccountData)?;
    let lower = Price { b_per_whole_a: request.lower_price, decimals_a };
    let upper = Price { b_per_whole_a: request.upper_price, decimals_a };

    range_for_prices(lower, upper, spacing).map_err(|error| {
        Stop::from(match error {
            RangeError::Inverted => Refusal::InvertedRange,
            RangeError::OutsideTicks => Refusal::PriceOutsideTicks,
            RangeError::Empty => Refusal::EmptyRange,
        })
    })
}

/// `initialize_dynamic_tick_array`, idempotent, with the rent payer as its funder.
fn initialize_tick_array(
    build: &mut Build<'_>,
    pool: &Address,
    array: &Address,
    start: i32,
) -> core::result::Result<(), BuildError> {
    let metas = [Meta::readonly(pool), Meta::rent_payer(), Meta::writable(array), Meta::readonly(&SYSTEM)];
    let data: Vec<u8> = [&INITIALIZE_DYNAMIC_TICK_ARRAY[..], &start.to_le_bytes(), &[u8::from(true)]].concat();

    build.instruction(&WHIRLPOOL_PROGRAM, &metas, &data)
}

struct OpenedPosition<'a> {
    owner: &'a Address,
    pool: &'a Address,
    position: &'a Address,
    position_address: &'a Address,
    position_token_account: &'a Address,
    range: TickRange,
}

/// `open_position_with_token_extensions` with Orca's token metadata, with the rent payer as its
/// funder. The program mints the position token to the owner's associated token account.
fn open_position(build: &mut Build<'_>, opened: &OpenedPosition<'_>) -> core::result::Result<(), BuildError> {
    let metas = [
        Meta::rent_payer(),
        Meta::readonly(opened.owner),
        Meta::writable(opened.position_address),
        Meta::writable_signer(opened.position),
        Meta::writable(opened.position_token_account),
        Meta::readonly(opened.pool),
        Meta::readonly(&TOKEN_2022),
        Meta::readonly(&SYSTEM),
        Meta::readonly(&ASSOCIATED_TOKEN),
        Meta::readonly(&METADATA_UPDATE_AUTHORITY),
    ];
    let data: Vec<u8> = [
        &OPEN_POSITION_WITH_TOKEN_EXTENSIONS[..],
        &opened.range.lower.to_le_bytes(),
        &opened.range.upper.to_le_bytes(),
        &[u8::from(true)],
    ]
    .concat();

    build.instruction(&WHIRLPOOL_PROGRAM, &metas, &data)
}
