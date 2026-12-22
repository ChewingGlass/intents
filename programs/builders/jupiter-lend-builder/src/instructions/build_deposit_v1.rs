//! `deposit_with_min_amount_out`: Jupiter mints the shares and fails the deposit when they are
//! fewer than the caller's floor.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::{ASSOCIATED_TOKEN, SYSTEM, TOKEN};
use intents_builder::refusal::finish;
use intents_builder::token::{token_account_amount, TokenAccount};
use intents_builder::{Build, Meta};

use crate::refusals::{Refusal, Stop};
use crate::{LENDING_PROGRAM, LIQUIDITY_PROGRAM};

const DEPOSIT_WITH_MIN_AMOUNT_OUT: [u8; 8] = [116, 144, 16, 97, 118, 109, 40, 119];

#[derive(Accounts)]
pub struct BuildDepositV1 {
    pub market: Nested<crate::market::Market>,
    pub owner: AddressOnly,
    pub owner_asset_account: Loaded<Option<TokenAccount<'static>>>,
    pub owner_share_account: Loaded<Option<TokenAccount<'static>>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildDepositV1Args<'a> {
    pub amount: u64,
    pub min_shares: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildDepositV1>, args: BuildDepositV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildDepositV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(build_deposit(&mut build, &ctx.accounts, &args), build)
}

fn build_deposit(
    build: &mut Build<'_>,
    accounts: &BuildDepositV1,
    deposit: &BuildDepositV1Args<'_>,
) -> core::result::Result<(), Stop> {
    check(accounts, deposit)?;

    let share_mint = accounts.market.share_mint.address();

    build.ensure_associated_token_account(
        &accounts.owner_share_account,
        accounts.owner.address(),
        share_mint,
        &TOKEN,
    )?;

    build.instruction(&LENDING_PROGRAM, &metas(accounts), &data(deposit))?;
    build.output(share_mint.as_ref());

    Ok(())
}

fn check(accounts: &BuildDepositV1, deposit: &BuildDepositV1Args<'_>) -> core::result::Result<(), Stop> {
    if deposit.amount == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    accounts.market.check()?;

    let balance = token_account_amount(
        &accounts.owner_asset_account,
        accounts.owner.address(),
        accounts.market.asset.address(),
        &TOKEN,
    )?;

    if balance.unwrap_or_default().raw() < deposit.amount {
        return Err(Refusal::InsufficientBalance.into());
    }

    let shares = accounts.market.shares_at_last_price(deposit.amount);

    match shares.is_some_and(|shares| shares < deposit.min_shares) {
        true => Err(Refusal::MinSharesNotMet.into()),
        false => Ok(()),
    }
}

/// The accounts of `deposit_with_min_amount_out`, in the order of its IDL.
fn metas(accounts: &BuildDepositV1) -> [Meta; 17] {
    let market = &accounts.market;

    [
        Meta::writable_signer(accounts.owner.address()),
        Meta::writable(accounts.owner_asset_account.address()),
        Meta::writable(accounts.owner_share_account.address()),
        Meta::readonly(market.asset.address()),
        Meta::readonly(market.lending_admin.address()),
        Meta::writable(market.vault.address()),
        Meta::writable(market.share_mint.address()),
        Meta::writable(market.token_reserve.address()),
        Meta::writable(market.supply_position.address()),
        Meta::readonly(market.rate_model.address()),
        Meta::writable(market.liquidity_vault.address()),
        Meta::writable(market.liquidity.address()),
        Meta::readonly(&LIQUIDITY_PROGRAM),
        Meta::readonly(market.rewards_rate_model.address()),
        Meta::readonly(&TOKEN),
        Meta::readonly(&ASSOCIATED_TOKEN),
        Meta::readonly(&SYSTEM),
    ]
}

fn data(deposit: &BuildDepositV1Args<'_>) -> Vec<u8> {
    [&DEPOSIT_WITH_MIN_AMOUNT_OUT[..], &deposit.amount.to_le_bytes(), &deposit.min_shares.to_le_bytes()].concat()
}
