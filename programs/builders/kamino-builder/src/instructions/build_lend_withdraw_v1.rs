//! `build_lend_withdraw_v1`: the owner's asset account when it does not exist, then a klend
//! `refresh_reserve` and a `redeem_reserve_collateral` of `shares`. A withdrawal of SOL redeems into
//! a new wrapped SOL account, and closes it after the redemption, so the owner gets lamports.
//!
//! `redeem_reserve_collateral` has no minimum. The interface's `inflow` postcondition holds
//! `min_amount`, and the builder refuses a redemption that its estimate already puts below it.

use anchor_lang::prelude::*;
use intents_builder::programs::TOKEN;
use intents_builder::refusal::common::Common;
use intents_builder::token::token_account_amount;
use intents_builder::wrapped_sol::Holding;
use intents_builder::Build;
use klend_interface::state::Reserve;
use pinocchio::error::ProgramError;

use crate::instructions::BuildReserveV1;
use crate::kamino::{self, address, pubkey, ShareMintOutputs};
use crate::lend;
use crate::refusal::{finish, Refusal, Stop};

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildLendWithdrawV1Args<'a> {
    pub shares: u64,
    pub min_amount: u64,
    pub bumps: &'a [u8],
}

struct Withdrawal {
    shares: u64,
    min_amount: u64,
    owner_lamports: u64,
}

pub(crate) fn handler(ctx: &mut Context<BuildReserveV1>, args: BuildLendWithdrawV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let withdrawal = Withdrawal {
        shares: args.shares,
        min_amount: args.min_amount,
        owner_lamports: ctx.accounts.owner.sol_balance(),
    };

    finish(build_withdrawal(&mut build, &ctx.accounts, &withdrawal), build)
}

fn build_withdrawal(
    build: &mut Build<'_>,
    accounts: &BuildReserveV1,
    withdrawal: &Withdrawal,
) -> core::result::Result<(), Stop> {
    let reserve_account = accounts.reserve.read()?;
    let reserve = &reserve_account.state;
    let liquidity = lend::owner_liquidity(reserve, accounts)?;

    if let Some(refusal) = precondition(reserve, accounts, &liquidity, withdrawal)? {
        return Err(refusal.into());
    }

    match &liquidity {
        Holding::Token => build.ensure_associated_token_account(
            &accounts.owner_asset_account,
            accounts.owner.address(),
            &address(&reserve.liquidity.mint_pubkey),
            &address(&reserve.liquidity.token_program),
        )?,
        Holding::Sol(wrapped) => build.open_wrapped_sol(wrapped, 0)?,
    }

    let destination = liquidity.account(accounts.owner_asset_account.address());
    kamino::push(build, &lend::refresh(pubkey(accounts.reserve.address()), reserve))?;
    kamino::push(build, &lend::redeem(accounts, destination, reserve, withdrawal.shares))?;

    if let Holding::Sol(wrapped) = &liquidity {
        build.close_wrapped_sol(wrapped)?;
    }

    Ok(build.outputs(&ShareMintOutputs { share_mint: address(&reserve.collateral.mint_pubkey) })?)
}

/// The liquidity is an estimate from the reserve as the account holds it. The refresh accrues
/// interest first, so klend pays a little more. SOL goes only to a new wrapped SOL account, because
/// the build closes only an account that it creates.
fn precondition(
    reserve: &Reserve,
    accounts: &BuildReserveV1,
    liquidity: &Holding,
    withdrawal: &Withdrawal,
) -> Result<Option<Refusal>> {
    let balance = token_account_amount(
        &accounts.owner_share_account,
        accounts.owner.address(),
        &address(&reserve.collateral.mint_pubkey),
        &TOKEN,
    )?
    .unwrap_or_default()
    .raw();
    let liquidity_out = lend::liquidity_for(reserve, withdrawal.shares).ok_or(ProgramError::ArithmeticOverflow)?;
    let rent_needed = match liquidity {
        Holding::Token => 0,
        Holding::Sol(wrapped) => wrapped.lamports_needed(0)?,
    };
    let checks = [
        (withdrawal.shares == 0, Refusal::Common(Common::ZeroShares)),
        (!lend::flags(reserve).takes_redemptions, Refusal::ReserveClosed),
        (balance < withdrawal.shares, Refusal::Common(Common::InsufficientShares)),
        (withdrawal.owner_lamports < rent_needed, Refusal::Common(Common::NoSolForWrappedRent)),
        (liquidity_out > u128::from(reserve.liquidity.total_available_amount), Refusal::InsufficientLiquidity),
        (liquidity_out < u128::from(withdrawal.min_amount), Refusal::AmountBelowMinimum),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}
