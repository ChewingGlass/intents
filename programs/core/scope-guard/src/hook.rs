//! The accounts of the registry's hooks. The claim in the hook data names the scope, the principal
//! and the tracked accounts. The executor PDA signs both hooks, so only the registry writes a claim.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::TryAccounts;
use bytemuck::Zeroable;
use intents_spec::registry::guard_hook::GuardClaimHeadV2;

use crate::holdings::HoldingReader;
use crate::state::{address, Holding, MAX_TRACKED};

/// A hook's declared accounts, and the accounts after them.
pub struct Hook<'a, T> {
    pub accounts: T,
    pub remaining: &'a [AccountView],
}

impl<'a, T: TryAccounts> Hook<'a, T> {
    pub fn load(program_id: &Address, views: &'a [AccountView]) -> Result<Self> {
        let (declared, remaining) = views.split_at_checked(T::HEADER_SIZE).ok_or(ProgramError::NotEnoughAccountKeys)?;
        let (accounts, _, _) = T::try_accounts(program_id, declared, &[])?;

        Ok(Self { accounts, remaining })
    }
}

#[allow(clippy::disallowed_types, reason = "a wallet that any program can own, whose value the hook measures")]
pub type MeasuredWallet = UncheckedAccount;

/// The accounts that the claim names.
pub struct ClaimedAccounts<'a> {
    pub scope: &'a AccountView,
    pub counter: &'a AccountView,
    pub principal: &'a AccountView,
}

impl ClaimedAccounts<'_> {
    /// The tracked accounts of `remaining`, when the claim names these accounts and the tracked set.
    /// The scope guard reads none of the tail accounts after them.
    pub fn tracked<'r>(&self, head: &GuardClaimHeadV2, remaining: &'r [AccountView]) -> Result<&'r [AccountView]> {
        require!(head.scope == address(self.scope), ProgramError::InvalidArgument);
        require!(head.principal == address(self.principal), ProgramError::InvalidArgument);

        let (tracked, tail) =
            remaining.split_at_checked(usize::from(head.tracked_count)).ok_or(ProgramError::NotEnoughAccountKeys)?;
        require!(
            tail.len() == usize::from(head.tail_count) && tracked.len() < MAX_TRACKED,
            ProgramError::InvalidArgument
        );

        let keys: Vec<u8> = tracked.iter().flat_map(|view| view.address().to_bytes()).collect();
        require!(anchor_lang::sha256(&keys) == head.tracked_hash, ProgramError::InvalidArgument);

        Ok(tracked)
    }

    /// The holding of the principal in `view`. The counter holds none of the principal's value.
    pub fn holding(&self, view: &AccountView) -> Result<Holding> {
        if view.address() == self.counter.address() {
            return Ok(Holding::zeroed());
        }

        HoldingReader::read(view, &address(self.principal))
    }

    /// The principal, then the tracked accounts, in the order of the counter's holdings.
    pub fn holders<'v>(&'v self, tracked: &'v [AccountView]) -> impl Iterator<Item = &'v AccountView> {
        core::iter::once(self.principal).chain(tracked)
    }
}
