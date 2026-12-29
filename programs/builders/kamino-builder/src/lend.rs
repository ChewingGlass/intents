//! A klend reserve as a vault: the owner deposits the reserve's liquidity for its collateral token,
//! and redeems the collateral token for liquidity. Each klend instruction follows a
//! `refresh_reserve`, as the klend SDK sends them.
//!
//! The asset of a wrapped SOL reserve can also be the System program, for SOL. The build then moves
//! the liquidity through the owner's wrapped SOL account (`intents_builder::wrapped_sol`).

use intents_builder::programs::SYSTEM;
use intents_builder::wrapped_sol::{Holding, WrappedSol, WRAPPED_SOL};
use klend_interface::instructions::deposit::{deposit_reserve_liquidity, DepositReserveLiquidityAccounts};
use klend_interface::instructions::refresh::{refresh_reserve, RefreshReserveAccounts};
use klend_interface::instructions::withdraw::{redeem_reserve_collateral, RedeemReserveCollateralAccounts};
use klend_interface::state::Reserve;
use pinocchio::address::Address;
use solana_instruction_2::Instruction;
use solana_pubkey::Pubkey;

use crate::instructions::BuildReserveV1;
use crate::kamino::{address, pubkey};
use crate::refusal::{Refusal, Stop};
use crate::reserve::{self, lending_market_authority};

/// The address that klend writes for an oracle that a reserve does not use, as well as the default address.
const NULL_ORACLE: Pubkey = Pubkey::from_str_const("nu11111111111111111111111111111111111111111");

/// The reserve flags that stop a deposit, a redemption, or both.
pub(crate) struct ReserveFlags {
    pub(crate) takes_deposits: bool,
    pub(crate) takes_redemptions: bool,
}

pub(crate) fn flags(reserve: &Reserve) -> ReserveFlags {
    let config = &reserve.config;
    let emergency = config.emergency_mode != 0;

    ReserveFlags {
        takes_deposits: config.status == 0 && !emergency && config.block_ctoken_usage == 0,
        takes_redemptions: !emergency,
    }
}

/// Where the owner's liquidity moves: its token account of the asset, or its SOL through a
/// temporary wrapped SOL account.
pub(crate) fn owner_liquidity(reserve: &Reserve, accounts: &BuildReserveV1) -> Result<Holding, Stop> {
    match is_sol(accounts.asset.address(), &address(&reserve.liquidity.mint_pubkey))? {
        false => Ok(Holding::Token),
        true => Ok(Holding::Sol(WrappedSol::of(accounts.owner.address())?)),
    }
}

/// The asset is the reserve's liquidity mint, or the System program for SOL in a wrapped SOL reserve.
fn is_sol(asset: &Address, liquidity_mint: &Address) -> Result<bool, Refusal> {
    match (asset == liquidity_mint, *asset == SYSTEM, *liquidity_mint == WRAPPED_SOL) {
        (true, _, _) => Ok(false),
        (false, true, true) => Ok(true),
        (false, true, false) => Err(Refusal::NotWrappedSol),
        (false, false, _) => Err(Refusal::AssetMismatch),
    }
}

/// Each oracle that the refresh does not read is the klend program, which Anchor reads as no
/// account. Since klend 1.29.0 the refresh reads only the Scope prices. The bytes of the Pyth and
/// Switchboard configuration are padding, and a reserve that no refresh wrote since the upgrade can
/// still hold old addresses there.
pub(crate) fn refresh(address: Pubkey, reserve: &Reserve) -> Instruction {
    let scope_prices = reserve.config.token_info.scope_configuration.price_feed;

    refresh_reserve(RefreshReserveAccounts {
        reserve: address,
        lending_market: reserve.lending_market,
        pyth_oracle: None,
        switchboard_price_oracle: None,
        switchboard_twap_oracle: None,
        scope_prices: (scope_prices != Pubkey::default() && scope_prices != NULL_ORACLE).then_some(scope_prices),
    })
}

/// `liquidity` is the account that the owner's liquidity leaves from.
pub(crate) fn deposit(accounts: &BuildReserveV1, liquidity: &Address, reserve: &Reserve, amount: u64) -> Instruction {
    let deposit_accounts = DepositReserveLiquidityAccounts {
        owner: pubkey(accounts.owner.address()),
        reserve: pubkey(accounts.reserve.address()),
        lending_market: reserve.lending_market,
        lending_market_authority: lending_market_authority(&reserve.lending_market),
        reserve_liquidity_mint: reserve.liquidity.mint_pubkey,
        reserve_liquidity_supply: reserve.liquidity.supply_vault,
        reserve_collateral_mint: reserve.collateral.mint_pubkey,
        user_source_liquidity: pubkey(liquidity),
        user_destination_collateral: pubkey(accounts.owner_share_account.address()),
        liquidity_token_program: reserve.liquidity.token_program,
    };

    deposit_reserve_liquidity(deposit_accounts, amount)
}

/// `liquidity` is the account that the owner's liquidity goes to.
pub(crate) fn redeem(
    accounts: &BuildReserveV1,
    liquidity: &Address,
    reserve: &Reserve,
    collateral: u64,
) -> Instruction {
    let redeem_accounts = RedeemReserveCollateralAccounts {
        owner: pubkey(accounts.owner.address()),
        lending_market: reserve.lending_market,
        reserve: pubkey(accounts.reserve.address()),
        lending_market_authority: lending_market_authority(&reserve.lending_market),
        reserve_liquidity_mint: reserve.liquidity.mint_pubkey,
        reserve_collateral_mint: reserve.collateral.mint_pubkey,
        reserve_liquidity_supply: reserve.liquidity.supply_vault,
        user_source_collateral: pubkey(accounts.owner_share_account.address()),
        user_destination_liquidity: pubkey(liquidity),
        liquidity_token_program: reserve.liquidity.token_program,
    };

    redeem_reserve_collateral(redeem_accounts, collateral)
}

/// The collateral that klend mints for `liquidity`, rounded down, from the reserve as the account
/// holds it. The refresh accrues interest first, so klend mints at most this. An empty reserve
/// mints one for one.
pub(crate) fn collateral_for(reserve: &Reserve, liquidity: u64) -> Option<u128> {
    let supply = reserve.collateral.mint_total_supply;
    let total = reserve::total_liquidity(reserve)?;

    if supply == 0 || total == 0 {
        return Some(u128::from(liquidity));
    }

    u128::from(liquidity).checked_mul(u128::from(supply))?.checked_div(total)
}

/// The liquidity that klend pays for `collateral`, rounded down, from the reserve as the account
/// holds it. The refresh accrues interest first, so klend pays at least about this.
pub(crate) fn liquidity_for(reserve: &Reserve, collateral: u64) -> Option<u128> {
    let supply = reserve.collateral.mint_total_supply;

    if supply == 0 {
        return Some(u128::from(collateral));
    }

    u128::from(collateral).checked_mul(reserve::total_liquidity(reserve)?)?.checked_div(u128::from(supply))
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use bytemuck::Zeroable;
    use klend_interface::state::PodU128;
    use klend_interface::KLEND_PROGRAM_ID;

    use super::*;

    /// 1,000 tokens available and 500 lent, with 1,200 collateral tokens: 1.25 tokens each.
    fn reserve() -> Reserve {
        let mut reserve = Reserve::zeroed();
        reserve.liquidity.total_available_amount = 1_000;
        reserve.liquidity.borrowed_amount_sf = PodU128::from_primitive(500u128 << reserve::FRACTION_BITS);
        reserve.collateral.mint_total_supply = 1_200;

        reserve
    }

    #[test]
    fn collateral_and_liquidity_convert_at_the_exchange_rate_rounded_down() {
        assert_eq!(collateral_for(&reserve(), 125), Some(100));
        assert_eq!(collateral_for(&reserve(), 126), Some(100));
        assert_eq!(liquidity_for(&reserve(), 100), Some(125));
        assert_eq!(liquidity_for(&reserve(), 101), Some(126));
    }

    #[test]
    fn an_empty_reserve_converts_one_for_one() {
        let empty = Reserve::zeroed();

        assert_eq!(collateral_for(&empty, 7), Some(7));
        assert_eq!(liquidity_for(&empty, 7), Some(7));
    }

    #[test]
    fn sol_is_an_asset_only_of_a_wrapped_sol_reserve() {
        let usdc = Address::new_from_array([7; 32]);

        assert_eq!(is_sol(&SYSTEM, &WRAPPED_SOL), Ok(true));
        assert_eq!(is_sol(&WRAPPED_SOL, &WRAPPED_SOL), Ok(false));
        assert_eq!(is_sol(&usdc, &usdc), Ok(false));
        assert_eq!(is_sol(&SYSTEM, &usdc), Err(Refusal::NotWrappedSol));
        assert_eq!(is_sol(&WRAPPED_SOL, &usdc), Err(Refusal::AssetMismatch));
    }

    fn oracles(reserve: &Reserve) -> Vec<Pubkey> {
        refresh(Pubkey::new_from_array([1; 32]), reserve).accounts.iter().skip(2).map(|meta| meta.pubkey).collect()
    }

    #[test]
    fn the_scope_prices_are_the_only_oracle_account() {
        let mut reserve = reserve();
        let scope = Pubkey::new_from_array([8; 32]);
        reserve.config.token_info.scope_configuration.price_feed = scope;
        reserve.config.token_info.pyth_configuration.price = Pubkey::new_from_array([7; 32]);
        reserve.config.token_info.switchboard_configuration.price_aggregator = Pubkey::new_from_array([6; 32]);
        reserve.config.token_info.switchboard_configuration.twap_aggregator = Pubkey::new_from_array([5; 32]);

        assert_eq!(oracles(&reserve), [KLEND_PROGRAM_ID, KLEND_PROGRAM_ID, KLEND_PROGRAM_ID, scope]);
    }

    #[test]
    fn an_unused_scope_feed_is_no_account() {
        let mut reserve = reserve();
        reserve.config.token_info.scope_configuration.price_feed = NULL_ORACLE;

        assert_eq!(oracles(&reserve), [KLEND_PROGRAM_ID; 4]);
    }
}
