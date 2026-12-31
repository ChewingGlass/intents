//! The accounts of the registry's hooks. The claim in the hook data names the scope, the principal
//! and the tracked accounts. The executor PDA signs both hooks, so only the registry writes a claim.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_spec::registry::guard_hook::GuardClaimHeadV1;

use crate::error::GuardError;
use crate::holdings::HoldingReader;
use crate::state::{address, Holding, MAX_TRACKED};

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
    pub fn tracked<'r>(&self, head: &GuardClaimHeadV1, remaining: &'r [AccountView]) -> Result<&'r [AccountView]> {
        require!(head.scope == address(self.scope), GuardError::WrongScope);
        require!(head.principal == address(self.principal), GuardError::WrongWallet);

        let (tracked, tail) =
            remaining.split_at_checked(usize::from(head.tracked_count)).ok_or(GuardError::WrongTrackedAccounts)?;
        require!(
            tail.len() == usize::from(head.tail_count) && tracked.len() < MAX_TRACKED,
            GuardError::WrongTrackedAccounts
        );

        let keys: Vec<&[u8]> = tracked.iter().map(|view| view.address().as_ref()).collect();
        require!(solana_sha256_hasher::hashv(&keys).to_bytes() == head.tracked_hash, GuardError::WrongTrackedAccounts);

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
