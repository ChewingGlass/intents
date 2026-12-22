//! The accounts and the preconditions of an earn market, which a deposit and a withdrawal share.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::TOKEN;
use intents_builder::token::TokenAccount;

use crate::refusals::{Refusal, Stop};
use crate::state::{LendingV1, LiquidityV1, UserSupplyPositionV1, EXCHANGE_PRICE_PRECISION};

/// The accounts of one earn market, in the order of the implementations. An `asset` that the vault
/// does not lend derives a supply position that does not exist, and the build refuses it by name.
#[derive(Accounts)]
pub struct Market {
    pub vault: Loaded<LendingV1>,
    #[account(owner = TOKEN)]
    pub asset: AddressOnly,
    pub share_mint: AddressOnly,
    pub lending_admin: AddressOnly,
    pub token_reserve: AddressOnly,
    pub supply_position: Loaded<Option<UserSupplyPositionV1>>,
    pub rate_model: AddressOnly,
    pub liquidity: Loaded<LiquidityV1>,
    pub liquidity_vault: Loaded<Option<TokenAccount<'static>>>,
    pub rewards_rate_model: AddressOnly,
}

impl Market {
    /// Refuses with the first precondition of the market that does not hold.
    pub(crate) fn check(&self) -> core::result::Result<(), Stop> {
        let lending = self.vault.read()?;

        if !same_address(&lending.mint, &self.asset) {
            return Err(Refusal::VaultAssetMismatch.into());
        }

        if !self.is_named_by(&lending) {
            return Err(Refusal::VaultAccountsMismatch.into());
        }

        if self.liquidity.read()?.is_locked() {
            return Err(Refusal::ProtocolLocked.into());
        }

        match self.supply_position.read_created().ok_or(ProgramError::UninitializedAccount)?.is_paused() {
            true => Err(Refusal::VaultPaused.into()),
            false => Ok(()),
        }
    }

    /// The shares that `amount` buys at the last price of the market, or `None` when the price is
    /// zero or the result does not fit a `u64`. A deposit first updates the price with the interest
    /// and the rewards since then. That update raises the price, so the deposit mints at most this
    /// many shares.
    pub(crate) fn shares_at_last_price(&self, amount: u64) -> Option<u64> {
        let lending = self.vault.read().ok()?;
        let price = u128::from(lending.token_exchange_price());
        let shares = u128::from(amount).checked_mul(EXCHANGE_PRICE_PRECISION)?.checked_div(price)?;

        u64::try_from(shares).ok()
    }

    fn is_named_by(&self, lending: &LendingV1) -> bool {
        same_address(&lending.f_token_mint, &self.share_mint)
            && same_address(&lending.token_reserves_liquidity, &self.token_reserve)
            && same_address(&lending.supply_position_on_liquidity, self.supply_position.address())
            && same_address(&lending.rewards_rate_model, &self.rewards_rate_model)
    }
}

fn same_address(stored: &[u8; 32], account: &Address) -> bool {
    stored == account.as_array()
}
