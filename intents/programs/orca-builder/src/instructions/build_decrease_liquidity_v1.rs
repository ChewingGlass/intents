//! `build_decrease_liquidity_v1`: withdraws `share_bps` of a held position's liquidity with
//! `decrease_liquidity_v2`, for at least `min_a` and `min_b`, which the program checks. The share
//! reads the position's liquidity, which only its holder changes.

use anchor_lang::prelude::*;
use sdp_intents_builder::Build;

use crate::held::{held_position, HeldAccounts};
use crate::liquidity::{close_sides, decrease_data, open_receiving_side};
use crate::refusal::{finish, Refusal, Stop};
use crate::share::liquidity_share;
use crate::WHIRLPOOL_PROGRAM;

/// The accounts of `orca.whirlpools.liquidity.remove`, in its order.
#[derive(Accounts)]
pub struct BuildDecreaseLiquidityV1 {
    pub owner: UncheckedAccount,
    pub position: UncheckedAccount,
    pub position_account: UncheckedAccount,
    pub token_a: UncheckedAccount,
    pub token_b: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildDecreaseLiquidityV1Args<'a> {
    pub share_bps: u16,
    pub min_a: u64,
    pub min_b: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(
    ctx: &mut Context<BuildDecreaseLiquidityV1>,
    args: BuildDecreaseLiquidityV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <BuildDecreaseLiquidityV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    #[allow(clippy::disallowed_methods, reason = "the owner's lamports fund a wrapped SOL account until its close")]
    let owner_lamports = ctx.accounts.owner.account().lamports();
    let accounts = HeldAccounts {
        owner: ctx.accounts.owner.account(),
        position: ctx.accounts.position.account(),
        position_account: ctx.accounts.position_account.account(),
        token_a: ctx.accounts.token_a.account(),
        token_b: ctx.accounts.token_b.account(),
    };
    let request = DecreaseRequest { share_bps: args.share_bps, min_a: args.min_a, min_b: args.min_b, owner_lamports };

    finish(build_decrease(&mut build, &accounts, &request), build)
}

struct DecreaseRequest {
    share_bps: u16,
    min_a: u64,
    min_b: u64,
    owner_lamports: u64,
}

fn build_decrease(
    build: &mut Build<'_>,
    accounts: &HeldAccounts<'_>,
    request: &DecreaseRequest,
) -> core::result::Result<(), Stop> {
    let Some(held) = held_position(build, accounts)? else {
        return Ok(());
    };

    let liquidity = liquidity_share(held.position.liquidity(), request.share_bps)?;

    if liquidity == 0 {
        return Err(Refusal::NothingToRemove.into());
    }

    open_receiving_side(build, &held.a, &held.owner, held.account_a, request.owner_lamports)?;
    open_receiving_side(build, &held.b, &held.owner, held.account_b, request.owner_lamports)?;

    let data = decrease_data(liquidity, request.min_a, request.min_b);
    build.instruction(&WHIRLPOOL_PROGRAM, &held.accounts().change_metas(), &data)?;

    Ok(close_sides(build, [&held.a, &held.b])?)
}
