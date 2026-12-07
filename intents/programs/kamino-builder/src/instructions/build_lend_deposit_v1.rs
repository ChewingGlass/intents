//! `build_lend_deposit_v1`: the owner's collateral token account when it does not exist, then a klend
//! `refresh_reserve` and a `deposit_reserve_liquidity` of `amount`. A deposit of SOL wraps `amount`
//! before the refresh, and closes a new wrapped SOL account after the deposit.
//!
//! `deposit_reserve_liquidity` has no minimum. The interface's `inflow` postcondition holds
//! `min_shares`, and the builder refuses a deposit that its estimate already puts below it.

use anchor_lang::prelude::*;
use klend_interface::state::Reserve;
use pinocchio::error::ProgramError;
use sdp_intents_builder::programs::TOKEN;
use sdp_intents_builder::token::token_account_amount;
use sdp_intents_builder::wrapped_sol::Holding;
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

struct Deposit {
    amount: u64,
    min_shares: u64,
    owner_lamports: u64,
}

pub(crate) fn handler(ctx: &mut Context<BuildReserveV1>, args: BuildLendDepositV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildReserveV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    #[allow(clippy::disallowed_methods, reason = "the owner's lamports pay for SOL that the build wraps")]
    let deposit = Deposit {
        amount: args.amount,
        min_shares: args.min_shares,
        owner_lamports: ctx.accounts.owner.account().lamports(),
    };

    finish(build_deposit(&mut build, &ctx.accounts.views(), &deposit), build)
}

fn build_deposit(
    build: &mut Build<'_>,
    accounts: &VaultAccounts<'_>,
    deposit: &Deposit,
) -> core::result::Result<(), Stop> {
    let reserve = reserve::state(accounts.vault)?;
    let liquidity = lend::owner_liquidity(&reserve, accounts)?;

    if let Some(refusal) = precondition(&reserve, accounts, &liquidity, deposit)? {
        return Err(refusal.into());
    }

    let share_mint = address(&reserve.collateral.mint_pubkey);
    build.ensure_associated_token_account(accounts.owner_share_account, accounts.owner, &share_mint, &TOKEN)?;

    if let Holding::Sol(wrapped) = &liquidity {
        build.open_wrapped_sol(wrapped, deposit.amount)?;
    }

    let source = liquidity.account(accounts.owner_asset_account.address());
    kamino::push(build, &lend::refresh(pubkey(accounts.vault.address()), &reserve))?;
    kamino::push(build, &lend::deposit(accounts, source, &reserve, deposit.amount))?;

    if let Holding::Sol(wrapped) = &liquidity {
        build.close_wrapped_sol(wrapped)?;
    }

    build.output(share_mint.as_ref());

    Ok(())
}

/// The collateral is an estimate from the reserve as the account holds it. The refresh accrues
/// interest first, so klend mints a little fewer. A SOL deposit draws on the owner's lamports.
fn precondition(
    reserve: &Reserve,
    accounts: &VaultAccounts<'_>,
    liquidity: &Holding,
    deposit: &Deposit,
) -> Result<Option<Refusal>> {
    let (balance, needed) = match liquidity {
        Holding::Token => {
            let balance = token_account_amount(
                accounts.owner_asset_account,
                accounts.owner,
                accounts.asset,
                &address(&reserve.liquidity.token_program),
            )?;

            (balance.unwrap_or_default().raw(), deposit.amount)
        }
        Holding::Sol(wrapped) => (deposit.owner_lamports, wrapped.lamports_needed(deposit.amount)?),
    };
    let total_after = reserve::total_liquidity(reserve).and_then(|total| total.checked_add(u128::from(deposit.amount)));
    let collateral = lend::collateral_for(reserve, deposit.amount);
    let (Some(total_after), Some(collateral)) = (total_after, collateral) else {
        return Err(ProgramError::ArithmeticOverflow);
    };
    let checks = [
        (deposit.amount == 0, Refusal::ZeroAmount),
        (!lend::flags(reserve).takes_deposits, Refusal::ReserveClosed),
        (balance < deposit.amount, Refusal::InsufficientBalance),
        (balance < needed, Refusal::NoSolForWrappedRent),
        (total_after > u128::from(reserve.config.deposit_limit), Refusal::DepositCapReached),
        (collateral < u128::from(deposit.min_shares), Refusal::SharesBelowMinimum),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}
