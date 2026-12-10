//! The rounds of the position reads. Round 1 reads the position and asks for its pool. Round 2 reads
//! the pool, and a read that needs the ticks or the price asks for the tick arrays of the range and
//! mint A, whose decimals price the range.

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use sdp_intents_builder::account::read;
use sdp_intents_builder::wrapped_sol::WRAPPED_SOL;
use sdp_intents_builder::{Build, BuildError};

use crate::liquidity::{position_of, range_array_starts, requested_mint, tick_array_address};
use crate::position::{fee_growth_outside, fees_owed, OwedFees, PositionV1};
use crate::price::PoolPrice;
use crate::refusal::{Refusal, Stop};
use crate::whirlpool::WhirlpoolHeadV1;

const NATIVE_DECIMALS: u8 = 9;
const MINT_DECIMALS: usize = 44;

/// A position and its pool, as the read found them.
pub struct Observed {
    pub position: PositionV1,
    pub pool: WhirlpoolHeadV1,
}

impl Observed {
    pub fn price(&self) -> PoolPrice {
        PoolPrice { sqrt_price: self.pool.sqrt_price(), tick_current: self.pool.tick_current_index() }
    }

    /// The pool's mints as a request names them, wrapped SOL as the System program.
    pub fn tokens(&self) -> [Address; 2] {
        [requested_mint(self.pool.mint_a()), requested_mint(self.pool.mint_b())]
    }
}

/// The position and its pool, or `None` while the build asks for the pool.
pub fn observe(
    build: &mut Build<'_>,
    position: &AccountView,
    position_account: &AccountView,
) -> Result<Option<Observed>, Stop> {
    let state = *position_of(position_account, position.address())?;

    let Some(read_accounts) = build.require_accounts(&[state.whirlpool()])? else {
        return Ok(None);
    };
    let [pool_view] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    let pool = *read::<WhirlpoolHeadV1>(pool_view).ok_or(Refusal::NotAWhirlpool)?;

    Ok(Some(Observed { position: state, pool }))
}

/// What the tick arrays and mint A add to an observed position.
pub struct Ticked {
    pub fees: OwedFees,
    pub decimals_a: u8,
}

/// The fees that the position owes now, and the decimals of mint A, or `None` while the build asks
/// for the tick arrays of the range and mint A.
pub fn tick(build: &mut Build<'_>, observed: &Observed) -> Result<Option<Ticked>, Stop> {
    let pool_address = observed.position.whirlpool();
    let spacing = observed.pool.tick_spacing();
    let [lower, upper] = range_array_starts(observed.position.range(), spacing)?;
    let arrays = [tick_array_address(build, &pool_address, lower)?, tick_array_address(build, &pool_address, upper)?];

    let Some(read_accounts) = build.require_accounts(&[arrays[0], arrays[1], observed.pool.mint_a()])? else {
        return Ok(None);
    };
    let [lower_array, upper_array, mint_a] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    let range = observed.position.range();
    let growth = |array: &AccountView, tick: i32| {
        fee_growth_outside(array, tick, spacing).map_err(|_| pinocchio::error::ProgramError::InvalidAccountData)
    };
    let fees = fees_owed(
        &observed.pool,
        &observed.position,
        growth(lower_array, range.lower)?,
        growth(upper_array, range.upper)?,
    );

    Ok(Some(Ticked {
        fees: fees.ok_or(pinocchio::error::ProgramError::ArithmeticOverflow)?,
        decimals_a: decimals(mint_a, &observed.pool.mint_a())
            .ok_or(pinocchio::error::ProgramError::InvalidAccountData)?,
    }))
}

fn decimals(mint: &AccountView, address: &Address) -> Option<u8> {
    match *address == WRAPPED_SOL {
        true => Some(NATIVE_DECIMALS),
        false => mint.try_borrow().ok().and_then(|data| data.get(MINT_DECIMALS).copied()),
    }
}
