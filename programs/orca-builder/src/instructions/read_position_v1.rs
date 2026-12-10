//! `read_position_v1`: a Whirlpool position, for the `liquidity.position` read interface. It builds
//! no instructions. The amounts are what the liquidity holds at the pool's price, rounded down as a
//! withdrawal rounds them. The fees are what the position owes now, as `quote_collect_fees_v1`
//! reads them.

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::Build;

use crate::observed::{observe, tick};
use crate::price::{amounts_for_liquidity, sqrt_price_at_tick, standing, Price, Standing};
use crate::refusal::{finish, Stop};

/// The accounts of `orca.whirlpools.liquidity.position`, in its order. The implementation derives
/// the position account from the position mint.
#[derive(Accounts)]
pub struct ReadPositionV1 {
    pub position: UncheckedAccount,
    pub position_account: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadPositionV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadPositionV1>, args: ReadPositionV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadPositionV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(read_position(&mut build, &ctx.accounts), build)
}

/// The outputs, in the interface's order: the amounts and the prices of the range as `u64`, whether
/// the price is in the range, both mints, the position mint, the pool, the liquidity, and the fees.
fn read_position(build: &mut Build<'_>, accounts: &ReadPositionV1) -> core::result::Result<(), Stop> {
    let Some(observed) = observe(build, accounts.position.account(), accounts.position_account.account())? else {
        return Ok(());
    };
    let Some(ticked) = tick(build, &observed)? else {
        return Ok(());
    };

    let range = observed.position.range();
    let amounts = amounts_for_liquidity(observed.price(), range, observed.position.liquidity())
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let price_at = |tick: i32| sqrt_price_at_tick(tick).map(|sqrt_price| Price::at(sqrt_price, ticked.decimals_a));
    let lower_price = price_at(range.lower).ok_or(ProgramError::InvalidAccountData)?;
    let upper_price = price_at(range.upper).ok_or(ProgramError::InvalidAccountData)?;
    let in_range = standing(observed.price().tick_current, range) == Standing::Inside;
    let [token_a, token_b] = observed.tokens();

    build.output(&amounts.a.to_le_bytes());
    build.output(&amounts.b.to_le_bytes());
    build.output(&lower_price.to_le_bytes());
    build.output(&upper_price.to_le_bytes());
    build.output(&[u8::from(in_range)]);
    build.output(token_a.as_ref());
    build.output(token_b.as_ref());
    build.output(accounts.position.address().as_ref());
    build.output(observed.position.whirlpool().as_ref());
    build.output(&observed.position.liquidity().to_le_bytes());
    build.output(&ticked.fees.a.to_le_bytes());
    build.output(&ticked.fees.b.to_le_bytes());

    Ok(())
}
