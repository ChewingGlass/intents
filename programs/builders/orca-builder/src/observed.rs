//! The rounds of the position reads. Round 1 reads the position and asks for its pool. Round 2 reads
//! the pool, and a read that needs the ticks or the price asks for the tick arrays of the range and
//! mint A, whose decimals price the range.

use intents_builder::account::read;
use intents_builder::outputs;
use intents_builder::token::Mint;
use intents_builder::wrapped_sol::{requested_mint, WRAPPED_SOL};
use intents_builder::Build;
use intents_spec::values::mint::NATIVE_MINT_DECIMALS;
use pinocchio::account::AccountView;
use pinocchio::address::Address;

use crate::instructions::ReadPositionV1;
use crate::liquidity::{position_of, range_array_starts, tick_array_address};
use crate::position::{fee_growth_outside, fees_owed, OwedFees, PositionV1};
use crate::price::PoolPrice;
use crate::refusal::{Refusal, Stop};
use crate::whirlpool::WhirlpoolHeadV1;

outputs! {
    /// The outputs of `liquidity.remove.quote` and `liquidity.collect.quote`.
    pub struct QuoteOutputs {
        pub min_a: u64,
        pub min_b: u64,
        pub token_a: Address,
        pub token_b: Address,
    }
}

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
        [requested_mint(&self.pool.mint_a()), requested_mint(&self.pool.mint_b())]
    }
}

/// The position and its pool.
pub fn observe(build: &mut Build<'_>, accounts: &ReadPositionV1) -> Result<Observed, Stop> {
    let state = *position_of(&accounts.position_account, &accounts.position)?;

    let [pool_view] = build.require(&[state.whirlpool()])?;

    let pool = *read::<WhirlpoolHeadV1>(pool_view).ok_or(Refusal::NotAWhirlpool)?;

    Ok(Observed { position: state, pool })
}

/// What the tick arrays and mint A add to an observed position.
pub struct Ticked {
    pub fees: OwedFees,
    pub decimals_a: u8,
}

/// The fees that the position owes now, and the decimals of mint A. The build asks for the tick
/// arrays of the range and mint A.
pub fn tick(build: &mut Build<'_>, observed: &Observed) -> Result<Ticked, Stop> {
    let pool_address = observed.position.whirlpool();
    let spacing = observed.pool.tick_spacing();
    let [lower, upper] = range_array_starts(observed.position.range(), spacing)?;
    let arrays = [tick_array_address(build, &pool_address, lower)?, tick_array_address(build, &pool_address, upper)?];

    let [lower_array, upper_array, mint_a] = build.require(&[arrays[0], arrays[1], observed.pool.mint_a()])?;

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

    Ok(Ticked {
        fees: fees.ok_or(pinocchio::error::ProgramError::ArithmeticOverflow)?,
        decimals_a: decimals(mint_a, &observed.pool.mint_a())
            .ok_or(pinocchio::error::ProgramError::InvalidAccountData)?,
    })
}

fn decimals(mint: &AccountView, address: &Address) -> Option<u8> {
    match *address == WRAPPED_SOL {
        true => Some(NATIVE_MINT_DECIMALS),
        false => Mint::read(mint).map(|mint| mint.decimals),
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(QuoteOutputs::FIELDS, "chewing.glass/liquidity.collect.quote");
        assert_outputs(QuoteOutputs::FIELDS, "chewing.glass/liquidity.remove.quote");
    }
}
