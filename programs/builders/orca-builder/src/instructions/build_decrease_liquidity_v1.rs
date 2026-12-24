//! `build_decrease_liquidity_v1`: withdraws `share_bps` of a held position's liquidity with
//! `decrease_liquidity_v2`, for at least `min_a` and `min_b`, which the program checks. The share
//! reads the position's liquidity, which only its holder changes.

use anchor_lang::prelude::*;
use intents_builder::Build;
use pinocchio::error::ProgramError;

use crate::bps::{liquidity_share, Bps};
use crate::held::held_position;
use crate::instructions::ChangePositionV1;
use crate::liquidity::decrease_data;
use crate::refusal::{finish, Refusal, Stop};
use crate::WHIRLPOOL_PROGRAM;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildDecreaseLiquidityV1Args<'a> {
    pub share_bps: u16,
    pub min_a: u64,
    pub min_b: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ChangePositionV1>, args: BuildDecreaseLiquidityV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_decrease(&mut build, &ctx.accounts, &args), build)
}

fn build_decrease(
    build: &mut Build<'_>,
    accounts: &ChangePositionV1,
    args: &BuildDecreaseLiquidityV1Args<'_>,
) -> core::result::Result<(), Stop> {
    let held = held_position(build, accounts)?;

    let share = Bps::share(args.share_bps)?;
    let liquidity = liquidity_share(held.position.liquidity(), share).ok_or(ProgramError::ArithmeticOverflow)?;

    if liquidity == 0 {
        return Err(Refusal::NothingToRemove.into());
    }

    held.open_receiving_sides(build)?;

    let data = decrease_data(liquidity, args.min_a, args.min_b);
    build.instruction(&WHIRLPOOL_PROGRAM, &held.accounts().change_metas(), &data)?;

    Ok(build.close_wrapped([held.a.holding(), held.b.holding()])?)
}
