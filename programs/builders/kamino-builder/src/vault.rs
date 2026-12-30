//! The kvault vault state, read in place, and what the vault holds across its reserves.

use alloc::vec::Vec;

use bytemuck::{Pod, Zeroable};
use intents_builder::account::ProgramAccount;
use intents_builder::Meta;
use kvault_interface::state::{SplDiscriminate, VaultAllocation, VaultState};
use kvault_interface::util::{readonly, writable};
use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::error::ProgramError;
use solana_instruction_2::AccountMeta;
use solana_pubkey::Pubkey;

use crate::kamino::{address, pubkey, KVAULT};
use crate::reserve::{self, FRACTION_BITS};

/// The account of a kvault vault.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct VaultV1 {
    discriminator: [u8; 8],
    pub(crate) state: VaultState,
}

impl ProgramAccount for VaultV1 {
    const OWNER: Address = KVAULT;
    const DISCRIMINATOR: &'static [u8] = VaultState::SPL_DISCRIMINATOR_SLICE;
}

/// The allocations that name a reserve, in slot order. Every kvault instruction names their
/// reserves in this order, and `require_accounts` returns the reserves in it.
pub(crate) fn allocations(state: &VaultState) -> impl Iterator<Item = &VaultAllocation> {
    state.vault_allocation_strategy.iter().filter(|allocation| allocation.reserve != Pubkey::default())
}

pub(crate) fn reserve_addresses(state: &VaultState) -> Vec<Address> {
    allocations(state).map(|allocation| address(&allocation.reserve)).collect()
}

/// [`refresh_accounts`] in the form of the build.
pub(crate) fn refresh_metas(reserves: &[AccountView]) -> Result<Vec<Meta>, ProgramError> {
    let mut metas = Vec::with_capacity(reserves.len().saturating_mul(2));
    metas.extend(reserves.iter().map(|view| Meta::writable(view.address())));

    for view in reserves {
        metas.push(Meta::readonly(&address(&reserve::listed(view)?.state.lending_market)));
    }

    Ok(metas)
}

/// The remaining accounts of a kvault instruction, which the kvault program refreshes by CPI: each
/// reserve, writable, then each lending market.
pub(crate) fn refresh_accounts(reserves: &[AccountView]) -> Result<Vec<AccountMeta>, ProgramError> {
    let lending_markets = reserves
        .iter()
        .map(|view| reserve::listed(view).map(|reserve| readonly(reserve.state.lending_market)))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(reserves.iter().map(|view| writable(pubkey(view.address()))).chain(lending_markets).collect())
}

/// What the vault holds, in tokens, against the shares that it issued. The reserves are as the
/// accounts hold them, so the kvault program, which refreshes them first, can find more.
pub(crate) struct Holdings {
    pub(crate) aum: u128,
    pub(crate) shares_issued: u64,
    pub(crate) token_available: u64,
}

impl Holdings {
    /// `reserves` are the reserves of [`allocations`], in order.
    pub(crate) fn read(state: &VaultState, reserves: &[AccountView]) -> Result<Self, ProgramError> {
        let invested = allocations(state).zip(reserves).try_fold(0u128, |sum, (allocation, view)| {
            let reserve = reserve::listed(view)?;

            reserve::invested(allocation, &reserve.state)
                .and_then(|tokens| sum.checked_add(tokens))
                .ok_or(ProgramError::ArithmeticOverflow)
        })?;
        let pending_fees = u128::from(state.pending_fees_sf).checked_shr(FRACTION_BITS);
        let aum = pending_fees
            .and_then(|fees| u128::from(state.token_available).checked_add(invested)?.checked_sub(fees))
            .ok_or(ProgramError::ArithmeticOverflow)?;

        Ok(Self { aum, shares_issued: state.shares_issued, token_available: state.token_available })
    }

    /// With no shares or no tokens, one share counts as one token.
    pub(crate) fn tokens_for(&self, shares: u64) -> Option<u128> {
        if self.shares_issued == 0 {
            return Some(u128::from(shares));
        }

        u128::from(shares).checked_mul(self.aum)?.checked_div(u128::from(self.shares_issued))
    }

    pub(crate) fn shares_for(&self, tokens: u128) -> Option<u128> {
        if self.aum == 0 {
            return Some(tokens);
        }

        tokens.checked_mul(u128::from(self.shares_issued))?.checked_div(self.aum)
    }
}
