//! `build_lend_deposit_v1`: the owner's collateral token account when it does not exist, then a klend
//! `refresh_reserve` and a `deposit_reserve_liquidity` of `amount`.
//!
//! `deposit_reserve_liquidity` has no minimum. The interface's `inflow` postcondition holds
//! `min_shares`, and the builder refuses a deposit that its estimate already puts below it.

use anchor_lang::prelude::*;
use klend_interface::state::Reserve;
use pinocchio::error::ProgramError;
use sdp_intents_builder::programs::TOKEN;
use sdp_intents_builder::token::token_account_amount;
use sdp_intents_builder::Build;

use crate::instructions::BuildReserveV1;
use crate::kamino::{self, address, pubkey};
use crate::lend;
use crate::refusal::{finish, Refusal, Stop};
use crate::reserve;
use crate::vault::VaultAccounts;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildLendDepositV1Args<'a> {
    pub amount: u64,
    pub min_shares: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildReserveV1>, args: BuildLendDepositV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildReserveV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(build_deposit(&mut build, &ctx.accounts.views(), args.amount, args.min_shares), build)
}

fn build_deposit(
    build: &mut Build<'_>,
    accounts: &VaultAccounts<'_>,
    amount: u64,
    min_shares: u64,
) -> core::result::Result<(), Stop> {
    let reserve = reserve::state(accounts.vault)?;

    if let Some(refusal) = precondition(&reserve, accounts, amount, min_shares)? {
        return Err(refusal.into());
    }

    let share_mint = address(&reserve.collateral.mint_pubkey);
    build.create_associated_token_account_if_missing(
        accounts.owner_share_account,
        accounts.owner,
        &share_mint,
        &TOKEN,
    )?;

    kamino::push(build, &lend::refresh(pubkey(accounts.vault.address()), &reserve))?;
    kamino::push(build, &lend::deposit(accounts, &reserve, amount))?;
    build.output(share_mint.as_ref());

    Ok(())
}

/// The collateral is an estimate from the reserve as the account holds it. The refresh accrues
/// interest first, so klend mints a little fewer.
fn precondition(
    reserve: &Reserve,
    accounts: &VaultAccounts<'_>,
    amount: u64,
    min_shares: u64,
) -> Result<Option<Refusal>> {
    let balance = token_account_amount(accounts.owner_asset_account)?.unwrap_or(0);
    let total_after = reserve::total_liquidity(reserve).and_then(|total| total.checked_add(u128::from(amount)));
    let collateral = lend::collateral_for(reserve, amount);
    let (Some(total_after), Some(collateral)) = (total_after, collateral) else {
        return Err(ProgramError::ArithmeticOverflow);
    };
    let checks = [
        (address(&reserve.liquidity.mint_pubkey) != *accounts.asset, Refusal::AssetMismatch),
        (amount == 0, Refusal::ZeroAmount),
        (!lend::flags(reserve).takes_deposits, Refusal::ReserveClosed),
        (balance < amount, Refusal::InsufficientBalance),
        (total_after > u128::from(reserve.config.deposit_limit), Refusal::DepositCapReached),
        (collateral < u128::from(min_shares), Refusal::SharesBelowMinimum),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}
