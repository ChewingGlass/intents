//! `build_lend_withdraw_v1`: the owner's asset account when it does not exist, then a klend
//! `refresh_reserve` and a `redeem_reserve_collateral` of `shares`.
//!
//! `redeem_reserve_collateral` has no minimum. The interface's `inflow` postcondition holds
//! `min_amount`, and the builder refuses a redemption that its estimate already puts below it.

use anchor_lang::prelude::*;
use klend_interface::state::Reserve;
use pinocchio::error::ProgramError;
use sdp_intents_builder::token::token_account_amount;
use sdp_intents_builder::Build;

use crate::instructions::BuildReserveV1;
use crate::kamino::{self, address, pubkey};
use crate::lend;
use crate::refusal::{finish, Refusal, Stop};
use crate::reserve;
use crate::vault::VaultAccounts;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildLendWithdrawV1Args<'a> {
    pub shares: u64,
    pub min_amount: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildReserveV1>, args: BuildLendWithdrawV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildReserveV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(build_withdrawal(&mut build, &ctx.accounts.views(), args.shares, args.min_amount), build)
}

fn build_withdrawal(
    build: &mut Build<'_>,
    accounts: &VaultAccounts<'_>,
    shares: u64,
    min_amount: u64,
) -> core::result::Result<(), Stop> {
    let reserve = reserve::state(accounts.vault)?;

    if let Some(refusal) = precondition(&reserve, accounts, shares, min_amount)? {
        return Err(refusal.into());
    }

    build.create_associated_token_account_if_missing(
        accounts.owner_asset_account,
        accounts.owner,
        &address(&reserve.liquidity.mint_pubkey),
        &address(&reserve.liquidity.token_program),
    )?;

    kamino::push(build, &lend::refresh(pubkey(accounts.vault.address()), &reserve))?;
    kamino::push(build, &lend::redeem(accounts, &reserve, shares))?;
    build.output(reserve.collateral.mint_pubkey.as_ref());

    Ok(())
}

/// The liquidity is an estimate from the reserve as the account holds it. The refresh accrues
/// interest first, so klend pays a little more.
fn precondition(
    reserve: &Reserve,
    accounts: &VaultAccounts<'_>,
    shares: u64,
    min_amount: u64,
) -> Result<Option<Refusal>> {
    let balance = token_account_amount(accounts.owner_share_account)?.unwrap_or(0);
    let liquidity = lend::liquidity_for(reserve, shares).ok_or(ProgramError::ArithmeticOverflow)?;
    let checks = [
        (address(&reserve.liquidity.mint_pubkey) != *accounts.asset, Refusal::AssetMismatch),
        (shares == 0, Refusal::ZeroShares),
        (!lend::flags(reserve).takes_redemptions, Refusal::ReserveClosed),
        (balance < shares, Refusal::InsufficientShares),
        (liquidity > u128::from(reserve.liquidity.total_available_amount), Refusal::InsufficientLiquidity),
        (liquidity < u128::from(min_amount), Refusal::AmountBelowMinimum),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}
