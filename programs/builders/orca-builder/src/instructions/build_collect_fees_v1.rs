//! `build_collect_fees_v1`: pays a held position's fees to the owner with `collect_fees_v2`, and its
//! rewards with `collect_reward_v2` (`crate::rewards`). A position with liquidity first updates its
//! fees and rewards with `update_fees_and_rewards`, which the program refuses for a position without
//! liquidity.

use anchor_lang::prelude::*;
use intents_builder::Build;

use crate::held::held_position;
use crate::instructions::ChangePositionV1;
use crate::liquidity::{close_sides, collect_fees_data, UPDATE_FEES_AND_REWARDS};
use crate::refusal::{finish, Stop};
use crate::rewards::{claim_reward, reward_claims};
use crate::WHIRLPOOL_PROGRAM;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCollectFeesV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ChangePositionV1>, args: BuildCollectFeesV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ChangePositionV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(build_collect(&mut build, &ctx.accounts), build)
}

fn build_collect(build: &mut Build<'_>, accounts: &ChangePositionV1) -> core::result::Result<(), Stop> {
    let held = held_position(build, accounts)?;
    let claims = reward_claims(build, &held)?;

    held.open_receiving_sides(build)?;

    let liquidity = held.accounts();

    if held.position.liquidity() > 0 {
        build.instruction(&WHIRLPOOL_PROGRAM, &liquidity.update_fees_metas(), &UPDATE_FEES_AND_REWARDS)?;
    }

    build.instruction(&WHIRLPOOL_PROGRAM, &liquidity.collect_metas(), &collect_fees_data())?;
    claims.iter().try_for_each(|claim| claim_reward(build, &held, claim))?;

    Ok(close_sides(build, [&held.a, &held.b])?)
}
