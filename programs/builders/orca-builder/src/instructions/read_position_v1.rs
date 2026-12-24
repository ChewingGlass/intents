//! `read_position_v1`: a Whirlpool position, for the `liquidity.position` read interface. It builds
//! no instructions. The amounts are what the liquidity holds at the pool's price, rounded down as a
//! withdrawal rounds them. The fees are what the position owes now, as `quote_collect_fees_v1`
//! reads them.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::outputs;
use intents_builder::Build;
use pinocchio::error::ProgramError;

use crate::observed::{observe, tick};
use crate::position::PositionV1;
use crate::price::{amounts_for_liquidity, sqrt_price_at_tick, standing, Price, Standing};
use crate::refusal::{finish, Stop};

/// The accounts of `orca.whirlpools.liquidity.position`, `remove.quote` and `collect.quote`, in their
/// order. The implementations derive the position account from the position mint.
#[derive(Accounts)]
pub struct ReadPositionV1 {
    pub position: AddressOnly,
    pub position_account: Loaded<Option<PositionV1>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadPositionV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadPositionV1>, args: ReadPositionV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_position(&mut build, &ctx.accounts), build)
}

outputs! {
    /// The outputs of `liquidity.position`.
    struct PositionOutputs {
        amount_a: u64,
        amount_b: u64,
        lower_price: u64,
        upper_price: u64,
        in_range: bool,
        token_a: Address,
        token_b: Address,
        token: Address,
        pool: Address,
        liquidity: u128,
        fees_a: u64,
        fees_b: u64,
    }
}

fn read_position(build: &mut Build<'_>, accounts: &ReadPositionV1) -> core::result::Result<(), Stop> {
    let observed = observe(build, accounts)?;
    let ticked = tick(build, &observed)?;

    let range = observed.position.range();
    let amounts = amounts_for_liquidity(observed.price(), range, observed.position.liquidity())
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let price_at = |tick: i32| sqrt_price_at_tick(tick).map(|sqrt_price| Price::at(sqrt_price, ticked.decimals_a));
    let lower_price = price_at(range.lower).ok_or(ProgramError::InvalidAccountData)?;
    let upper_price = price_at(range.upper).ok_or(ProgramError::InvalidAccountData)?;
    let [token_a, token_b] = observed.tokens();

    let outputs = PositionOutputs {
        amount_a: amounts.a,
        amount_b: amounts.b,
        lower_price,
        upper_price,
        in_range: standing(observed.price().tick_current, range) == Standing::Inside,
        token_a,
        token_b,
        token: *accounts.position.address(),
        pool: observed.position.whirlpool(),
        liquidity: observed.position.liquidity(),
        fees_a: ticked.fees.a,
        fees_b: ticked.fees.b,
    };

    Ok(build.outputs(&outputs)?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(PositionOutputs::FIELDS, "chewing.glass/liquidity.position");
    }
}
