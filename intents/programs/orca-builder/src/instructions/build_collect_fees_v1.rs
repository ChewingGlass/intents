//! `build_collect_fees_v1`: pays a held position's fees to the owner with `collect_fees_v2`, and its
//! rewards with `collect_reward_v2` (`crate::rewards`). A position with liquidity first updates its
//! fees and rewards with `update_fees_and_rewards`, which the program refuses for a position without
//! liquidity.

use anchor_lang::prelude::*;
use sdp_intents_builder::Build;

use crate::held::{held_position, HeldAccounts};
use crate::liquidity::{close_sides, collect_fees_data, open_receiving_side, UPDATE_FEES_AND_REWARDS};
use crate::refusal::{finish, Stop};
use crate::rewards::{claim_reward, reward_claims};
use crate::WHIRLPOOL_PROGRAM;

/// The accounts of `orca.whirlpools.liquidity.collect`, in its order.
#[derive(Accounts)]
pub struct BuildCollectFeesV1 {
    pub owner: UncheckedAccount,
    pub position: UncheckedAccount,
    pub position_account: UncheckedAccount,
    pub token_a: UncheckedAccount,
    pub token_b: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCollectFeesV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildCollectFeesV1>, args: BuildCollectFeesV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <BuildCollectFeesV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    #[allow(clippy::disallowed_methods, reason = "the owner's lamports fund a wrapped SOL account until its close")]
    let owner_lamports = ctx.accounts.owner.account().lamports();
    let accounts = HeldAccounts {
        owner: ctx.accounts.owner.account(),
        position: ctx.accounts.position.account(),
        position_account: ctx.accounts.position_account.account(),
        token_a: ctx.accounts.token_a.account(),
        token_b: ctx.accounts.token_b.account(),
    };

    finish(build_collect(&mut build, &accounts, owner_lamports), build)
}

fn build_collect(
    build: &mut Build<'_>,
    accounts: &HeldAccounts<'_>,
    owner_lamports: u64,
) -> core::result::Result<(), Stop> {
    let Some(held) = held_position(build, accounts)? else {
        return Ok(());
    };
    let Some(claims) = reward_claims(build, &held)? else {
        return Ok(());
    };

    open_receiving_side(build, &held.a, &held.owner, held.account_a, owner_lamports)?;
    open_receiving_side(build, &held.b, &held.owner, held.account_b, owner_lamports)?;

    let liquidity = held.accounts();

    if held.position.liquidity() > 0 {
        build.instruction(&WHIRLPOOL_PROGRAM, &liquidity.update_fees_metas(), &UPDATE_FEES_AND_REWARDS)?;
    }

    build.instruction(&WHIRLPOOL_PROGRAM, &liquidity.collect_metas(), &collect_fees_data())?;
    claims.iter().try_for_each(|claim| claim_reward(build, &held, claim))?;

    Ok(close_sides(build, [&held.a, &held.b])?)
}
