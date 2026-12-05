//! The accounts and the preconditions of an earn market, which a deposit and a withdrawal share.

use anchor_lang::prelude::*;
use sdp_intents_builder::programs::TOKEN;

use crate::refusals::Refusal;
use sdp_intents_builder::account::read;

use crate::state::{LendingV1, LiquidityV1, UserSupplyPositionV1, EXCHANGE_PRICE_PRECISION};

/// The accounts of one earn market, in the order of the implementations.
#[derive(Accounts)]
pub struct Market {
    pub vault: UncheckedAccount,
    pub asset: UncheckedAccount,
    pub share_mint: UncheckedAccount,
    pub lending_admin: UncheckedAccount,
    pub token_reserve: UncheckedAccount,
    pub supply_position: UncheckedAccount,
    pub rate_model: UncheckedAccount,
    pub liquidity: UncheckedAccount,
    pub liquidity_vault: UncheckedAccount,
    pub rewards_rate_model: UncheckedAccount,
}

impl Market {
    /// The first precondition of the market that does not hold.
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        let Some(lending) = read::<LendingV1>(&self.vault) else {
            return Some(Refusal::NotAVault);
        };

        if !same_address(&lending.mint, &self.asset) {
            return Some(Refusal::VaultAssetMismatch);
        }

        if !self.asset.owned_by(&TOKEN) {
            return Some(Refusal::UnsupportedTokenProgram);
        }

        if !self.is_named_by(&lending) {
            return Some(Refusal::VaultAccountsMismatch);
        }

        let (Some(liquidity), Some(position)) =
            (read::<LiquidityV1>(&self.liquidity), read::<UserSupplyPositionV1>(&self.supply_position))
        else {
            return Some(Refusal::LiquidityUnreadable);
        };

        if liquidity.is_locked() {
            return Some(Refusal::ProtocolLocked);
        }

        position.is_paused().then_some(Refusal::VaultPaused)
    }

    /// The shares that `amount` buys at the last price of the market, or `None` when the price is
    /// zero or the result does not fit a `u64`. A deposit first updates the price with the interest
    /// and the rewards since then. That update raises the price, so the deposit mints at most this
    /// many shares.
    pub(crate) fn shares_at_last_price(&self, amount: u64) -> Option<u64> {
        let lending = read::<LendingV1>(&self.vault)?;
        let price = u128::from(lending.token_exchange_price());
        let shares = u128::from(amount).checked_mul(EXCHANGE_PRICE_PRECISION)?.checked_div(price)?;

        u64::try_from(shares).ok()
    }

    fn is_named_by(&self, lending: &LendingV1) -> bool {
        same_address(&lending.f_token_mint, &self.share_mint)
            && same_address(&lending.token_reserves_liquidity, &self.token_reserve)
            && same_address(&lending.supply_position_on_liquidity, &self.supply_position)
            && same_address(&lending.rewards_rate_model, &self.rewards_rate_model)
    }
}

fn same_address(stored: &[u8; 32], account: &AccountView) -> bool {
    stored == account.address().as_array()
}
