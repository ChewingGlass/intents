//! `read_lend_position_v1`: the owner's collateral of a klend reserve, what it redeems for, and both
//! mints, for the `vault.position` read interface. It builds no instructions. The collateral is
//! priced as klend redeems it (`reserve::redeemable`), as `kamino.lend.vault.withdraw.quote`
//! prices it.

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::programs::{SYSTEM, TOKEN};
use sdp_intents_builder::token::associated_token_amount;
use sdp_intents_builder::wrapped_sol::WRAPPED_SOL;
use sdp_intents_builder::Build;

use crate::kamino::{address, KLEND};
use crate::refusal::{finish, Stop};
use crate::reserve;

/// The accounts of the implementation, in its order. The implementation derives the owner's share
/// account from the collateral mint that the reserve names.
#[derive(Accounts)]
pub struct ReadLendPositionV1 {
    #[account(owner = KLEND)]
    pub reserve: UncheckedAccount,
    pub share_mint: UncheckedAccount,
    pub owner_share_account: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadLendPositionV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadLendPositionV1>, args: ReadLendPositionV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <ReadLendPositionV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let accounts = &ctx.accounts;

    finish(read_position(&mut build, accounts.reserve.account(), accounts.owner_share_account.account()), build)
}

/// The outputs are the shares and the assets, each a `u64`, then the share mint and the asset. An
/// owner with no share account holds no shares. The asset of a wrapped SOL reserve is the System
/// program, for SOL, as `vault.deposit` takes it.
fn read_position(
    build: &mut Build<'_>,
    reserve: &AccountView,
    owner_share_account: &AccountView,
) -> core::result::Result<(), Stop> {
    let state = reserve::state(reserve)?;
    let share_mint = address(&state.collateral.mint_pubkey);
    let shares = associated_token_amount(owner_share_account, &share_mint, &TOKEN)?.unwrap_or_default().raw();
    let assets = reserve::redeemable(shares, &state).and_then(|assets| u64::try_from(assets).ok());
    let assets = assets.ok_or(ProgramError::ArithmeticOverflow)?;
    let liquidity_mint = address(&state.liquidity.mint_pubkey);
    let asset = match liquidity_mint == WRAPPED_SOL {
        true => SYSTEM,
        false => liquidity_mint,
    };

    build.output(&shares.to_le_bytes());
    build.output(&assets.to_le_bytes());
    build.output(share_mint.as_ref());
    build.output(asset.as_ref());

    Ok(())
}
