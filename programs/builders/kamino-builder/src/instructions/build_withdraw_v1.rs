//! `build_withdraw_v1`: the owner's asset account when it does not exist, then one kvault `withdraw`
//! for each leg that `legs::plan` finds in the live reserve liquidity.
//!
//! The kvault `withdraw` has no minimum amount. The interface's `inflow` postcondition holds the
//! minimum, and the builder refuses a withdrawal that the estimate already puts below it.

use alloc::vec::Vec;
use intents_builder::refusal::common::Common;

use anchor_lang::prelude::*;
use intents_builder::programs::TOKEN;
use intents_builder::token::token_account_amount;
use intents_builder::{Build, Meta};
use kvault_interface::discriminators::WITHDRAW;
use kvault_interface::instructions::withdraw::WithdrawAccounts;
use kvault_interface::state::VaultState;
use kvault_interface::{KLEND_PROGRAM_ID, SYSVAR_INSTRUCTIONS_ID, TOKEN_PROGRAM_ID};
use pinocchio::error::ProgramError;
use solana_pubkey::Pubkey;

use crate::instructions::BuildVaultV1;
use crate::kamino::{address, pubkey, ShareMintOutputs, KVAULT};
use crate::legs::{self, Leg, Withdrawable};
use crate::refusal::{finish, Refusal, Stop};
use crate::reserve;
use crate::vault::{self, Holdings};

/// The kvault global config, the program address of `["global_config"]`.
const GLOBAL_CONFIG: Pubkey = Pubkey::from_str_const("BKyTcUe6daNG8HbgBix2ugdRHbykG2dK9hPBBqhUyoEX");

/// The kvault event authority, the program address of `["__event_authority"]`.
const EVENT_AUTHORITY: Pubkey = Pubkey::from_str_const("24tHwQyJJ9akVXxnvkekGfAoeUJXXS7mE6kQNioNySsK");

/// The accounts of a kvault `withdraw` before its refresh accounts.
const WITHDRAW_ACCOUNTS: usize = 25;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildWithdrawV1Args<'a> {
    pub shares: u64,
    pub min_amount: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildVaultV1>, args: BuildWithdrawV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_withdrawal(&mut build, &ctx.accounts, args.shares, args.min_amount), build)
}

fn build_withdrawal(
    build: &mut Build<'_>,
    accounts: &BuildVaultV1,
    shares: u64,
    min_amount: u64,
) -> core::result::Result<(), Stop> {
    let vault = accounts.vault.read()?;
    let state = &vault.state;

    if let Some(refusal) = precondition(state, accounts, shares)? {
        return Err(refusal.into());
    }

    let reserves = build.require_accounts(&vault::reserve_addresses(state))?;

    let holdings = Holdings::read(state, reserves)?;
    let withdrawable = withdrawable(state, reserves)?;

    if let Some(refusal) = liquidity(&holdings, &withdrawable, shares, min_amount)? {
        return Err(refusal.into());
    }

    let legs = legs::plan(&holdings, &withdrawable, shares)?;
    let leg_accounts = LegAccounts { state, accounts, reserves, refresh: vault::refresh_metas(reserves)? };

    build.ensure_associated_token_account(
        &accounts.owner_asset_account,
        accounts.owner.address(),
        &address(&state.token_mint),
        &address(&state.token_program),
    )?;

    for leg in &legs {
        leg_accounts.push(build, leg)?;
    }

    Ok(build.outputs(&ShareMintOutputs { share_mint: address(&state.shares_mint) })?)
}

fn precondition(state: &VaultState, accounts: &BuildVaultV1, shares: u64) -> Result<Option<Refusal>> {
    let balance = token_account_amount(
        &accounts.owner_share_account,
        accounts.owner.address(),
        &address(&state.shares_mint),
        &TOKEN,
    )?
    .unwrap_or_default()
    .raw();
    let checks = [
        (address(&state.token_mint) != *accounts.asset.address(), Refusal::AssetMismatch),
        (shares == 0, Refusal::Common(Common::ZeroShares)),
        (balance < shares, Refusal::Common(Common::InsufficientShares)),
        (vault::allocations(state).next().is_none(), Refusal::NoReserves),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}

fn withdrawable(state: &VaultState, reserves: &[AccountView]) -> Result<Vec<Withdrawable>> {
    vault::allocations(state)
        .zip(reserves)
        .enumerate()
        .map(|(position, (allocation, view))| {
            let tokens = reserve::withdrawable(allocation, &reserve::listed(view)?.state);

            Ok(Withdrawable { position, tokens: tokens.ok_or(ProgramError::ArithmeticOverflow)? })
        })
        .collect()
}

/// The tokens are an estimate before the withdrawal penalty, so a refusal below `min_amount` holds.
fn liquidity(
    holdings: &Holdings,
    withdrawable: &[Withdrawable],
    shares: u64,
    min_amount: u64,
) -> Result<Option<Refusal>> {
    let tokens = holdings.tokens_for(shares);
    let reachable = withdrawable
        .iter()
        .try_fold(u128::from(holdings.token_available), |sum, reserve| sum.checked_add(reserve.tokens));
    let (Some(tokens), Some(reachable)) = (tokens, reachable) else {
        return Err(ProgramError::ArithmeticOverflow);
    };
    let checks = [
        (tokens > reachable, Refusal::InsufficientLiquidity),
        (tokens < u128::from(min_amount), Refusal::AmountBelowMinimum),
    ];

    Ok(checks.into_iter().find_map(|(fails, refusal)| fails.then_some(refusal)))
}

/// What every leg of one withdrawal shares.
struct LegAccounts<'a> {
    state: &'a VaultState,
    accounts: &'a BuildVaultV1,
    reserves: &'a [AccountView],
    refresh: Vec<Meta>,
}

impl LegAccounts<'_> {
    /// One kvault `withdraw`. Its accounts join the leg's accounts and the refresh accounts that
    /// every leg shares, with no copy of either.
    fn push(&self, build: &mut Build<'_>, leg: &Leg) -> core::result::Result<(), Stop> {
        let accounts = withdraw_metas(&self.withdraw_accounts(leg)?);
        let data = [&WITHDRAW[..], &leg.shares.to_le_bytes()].concat();

        Ok(build.instruction_with_data(&KVAULT, accounts.iter().chain(&self.refresh), data)?)
    }

    fn withdraw_accounts(&self, leg: &Leg) -> Result<WithdrawAccounts> {
        let allocation = vault::allocations(self.state).nth(leg.position).ok_or(ProgramError::InvalidArgument)?;
        let view = self.reserves.get(leg.position).ok_or(ProgramError::InvalidArgument)?;
        let reserve_account = reserve::listed(view)?;
        let reserve = &reserve_account.state;
        let vault = pubkey(self.accounts.vault.address());
        let withdraw_accounts = WithdrawAccounts {
            user: pubkey(self.accounts.owner.address()),
            vault_state: vault,
            global_config: GLOBAL_CONFIG,
            token_vault: self.state.token_vault,
            base_vault_authority: self.state.base_vault_authority,
            user_token_ata: pubkey(self.accounts.owner_asset_account.address()),
            token_mint: self.state.token_mint,
            user_shares_ata: pubkey(self.accounts.owner_share_account.address()),
            shares_mint: self.state.shares_mint,
            token_program: self.state.token_program,
            shares_token_program: TOKEN_PROGRAM_ID,
            klend_program: KLEND_PROGRAM_ID,
            invested_vault_state: vault,
            reserve: allocation.reserve,
            ctoken_vault: allocation.ctoken_vault,
            lending_market: reserve.lending_market,
            lending_market_authority: reserve::lending_market_authority(&reserve.lending_market),
            reserve_liquidity_supply: reserve.liquidity.supply_vault,
            reserve_collateral_mint: reserve.collateral.mint_pubkey,
            reserve_collateral_token_program: TOKEN_PROGRAM_ID,
            instruction_sysvar_account: SYSVAR_INSTRUCTIONS_ID,
        };

        Ok(withdraw_accounts)
    }
}

/// The accounts of `kvault_interface::instructions::withdraw`, in its order, before the refresh
/// accounts.
fn withdraw_metas(accounts: &WithdrawAccounts) -> [Meta; WITHDRAW_ACCOUNTS] {
    let readonly = |pubkey: &Pubkey| Meta::readonly(&address(pubkey));
    let writable = |pubkey: &Pubkey| Meta::writable(&address(pubkey));

    [
        Meta::signer(&address(&accounts.user)),
        writable(&accounts.vault_state),
        readonly(&accounts.global_config),
        writable(&accounts.token_vault),
        readonly(&accounts.base_vault_authority),
        writable(&accounts.user_token_ata),
        writable(&accounts.token_mint),
        writable(&accounts.user_shares_ata),
        writable(&accounts.shares_mint),
        readonly(&accounts.token_program),
        readonly(&accounts.shares_token_program),
        readonly(&accounts.klend_program),
        readonly(&EVENT_AUTHORITY),
        Meta::readonly(&KVAULT),
        writable(&accounts.invested_vault_state),
        writable(&accounts.reserve),
        writable(&accounts.ctoken_vault),
        readonly(&accounts.lending_market),
        readonly(&accounts.lending_market_authority),
        writable(&accounts.reserve_liquidity_supply),
        writable(&accounts.reserve_collateral_mint),
        readonly(&accounts.reserve_collateral_token_program),
        readonly(&accounts.instruction_sysvar_account),
        readonly(&EVENT_AUTHORITY),
        Meta::readonly(&KVAULT),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_global_config_is_its_program_address() {
        let (derived, _) = kvault_interface::pda::global_config(&kvault_interface::KVAULT_PROGRAM_ID);

        assert_eq!(derived, GLOBAL_CONFIG);
    }

    #[test]
    fn the_event_authority_is_its_program_address() {
        let (derived, _) = kvault_interface::pda::event_authority(&kvault_interface::KVAULT_PROGRAM_ID);

        assert_eq!(derived, EVENT_AUTHORITY);
    }

    /// The interface crate builds the same instruction, so the accounts that a leg passes do not
    /// change.
    #[test]
    fn a_leg_is_the_withdraw_of_the_interface_crate() {
        let accounts = || {
            let key = |byte: u8| Pubkey::new_from_array([byte; 32]);

            WithdrawAccounts {
                user: key(1),
                vault_state: key(2),
                global_config: GLOBAL_CONFIG,
                token_vault: key(4),
                base_vault_authority: key(5),
                user_token_ata: key(6),
                token_mint: key(7),
                user_shares_ata: key(8),
                shares_mint: key(9),
                token_program: key(10),
                shares_token_program: TOKEN_PROGRAM_ID,
                klend_program: KLEND_PROGRAM_ID,
                invested_vault_state: key(2),
                reserve: key(14),
                ctoken_vault: key(15),
                lending_market: key(16),
                lending_market_authority: key(17),
                reserve_liquidity_supply: key(18),
                reserve_collateral_mint: key(19),
                reserve_collateral_token_program: TOKEN_PROGRAM_ID,
                instruction_sysvar_account: SYSVAR_INSTRUCTIONS_ID,
            }
        };
        let refresh = [Meta::writable(&Address::new_from_array([30; 32])), Meta::readonly(&KVAULT)];
        let refresh_accounts = refresh.iter().map(|meta| {
            let pubkey = pubkey(meta.address());

            match meta.role().writable() {
                true => kvault_interface::util::writable(pubkey),
                false => kvault_interface::util::readonly(pubkey),
            }
        });

        let expected = kvault_interface::instructions::withdraw::withdraw(accounts(), 77, refresh_accounts.collect());
        let metas = withdraw_metas(&accounts());
        let named =
            metas.iter().chain(&refresh).map(|meta| (*meta.address(), meta.role().writable(), meta.role().signer()));
        let expected_named =
            expected.accounts.iter().map(|meta| (address(&meta.pubkey), meta.is_writable, meta.is_signer));

        assert!(named.eq(expected_named));
        assert_eq!(expected.data, [&WITHDRAW[..], &77u64.to_le_bytes()].concat());
        assert_eq!(address(&expected.program_id), KVAULT);
    }
}
