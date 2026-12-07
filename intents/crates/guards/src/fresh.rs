//! The guards of what a signer's authority can create or mint. They come from the accounts that the
//! span can write, not from what the instructions claim to do.
//!
//! A guarded account that holds nothing before the span can end as a token account: one that does
//! not exist, a System account with no data, or a blank token account. If it ends owned by a key
//! whose authorities rule 3 keeps, it names no close authority, and no delegate unless a `delegates`
//! postcondition names that key, the mint, and the delegate. If it ends owned by another key, it is
//! not the associated token account of a kept key, so the span cannot create a signer's associated
//! token account and give it away. A blank account of a kept key keeps that owner.
//!
//! A mint whose mint authority is a kept key, before the span or, for a new mint, after it, grows its
//! supply by at most the inflows of that mint that the postconditions state.

use alloc::vec::Vec;

use sdp_intents_engine::token::{is_mint, DelegationState, OWNER};
use sdp_intents_engine::{associated_token_account, Condition};
use sdp_intents_spec::Address;

use crate::guards::{GuardInputs, GuardedAccount, NewAccountGuard};
use crate::kinds::{key_at, AccountState};
use crate::{GuardError, SnapshotView};

/// A mint's authority `COption` tag and key, and its supply.
const MINT_AUTHORITY_TAG: core::ops::Range<usize> = 0..4;
const MINT_AUTHORITY: u16 = 4;
pub(crate) const SUPPLY: core::ops::Range<usize> = 36..44;
const NONE: [u8; 4] = [0; 4];

/// A mint whose authority is a kept key before the span. Its supply ends at most `max`.
pub(crate) struct SupplyGuard {
    pub(crate) address: Address,
    pub(crate) max: u64,
}

/// A guarded account that holds nothing before the span. `kept_owner` is the kept key that owns it
/// as a blank token account, and `supply` is the most that it may mint if it ends a mint.
pub(crate) struct FreshGuard {
    pub(crate) address: Address,
    pub(crate) kept_owner: Option<Address>,
    pub(crate) supply: u64,
}

impl GuardInputs<'_> {
    pub(crate) fn supply_guards(
        &self,
        states: &[AccountState],
        fixed: &[Address],
    ) -> Result<Vec<SupplyGuard>, GuardError> {
        self.accounts
            .iter()
            .zip(states)
            .filter(|(account, state)| {
                **state == AccountState::Mint && mint_authority(account.data).is_some_and(|key| fixed.contains(&key))
            })
            .map(|(account, _)| {
                let supply = u64_at(account.data, SUPPLY.start).ok_or(GuardError::Violated)?;

                Ok(SupplyGuard { address: account.address, max: supply.saturating_add(self.minted(&account.address)) })
            })
            .collect()
    }

    /// The guards of the accounts that hold nothing before the span, other than an inflow's new
    /// account, whose own guard pins its owner, and a signing System account, whose frame guard
    /// keeps it a System account.
    pub(crate) fn fresh_guards(
        &self,
        states: &[AccountState],
        fixed: &[Address],
        new_accounts: &[NewAccountGuard],
    ) -> Result<Vec<FreshGuard>, GuardError> {
        let inflow_target = |address: &Address| new_accounts.iter().any(|guard| guard.address == *address);

        Ok(self
            .accounts
            .iter()
            .zip(states)
            .filter(|(account, _)| !inflow_target(&account.address))
            .filter_map(|(account, state)| {
                let kept_owner = match *state {
                    AccountState::Absent => None,
                    AccountState::Wallet if self.signers.contains(&account.address) => return None,
                    AccountState::Wallet => None,
                    AccountState::Token { blank: true } => {
                        key_at(account.data, offset(OWNER.start)).filter(|owner| fixed.contains(owner))
                    }
                    AccountState::Token { blank: false }
                    | AccountState::Nonce
                    | AccountState::Mint
                    | AccountState::Stake
                    | AccountState::ProgramData
                    | AccountState::Buffer
                    | AccountState::LookupTable
                    | AccountState::Vote
                    | AccountState::Loader
                    | AccountState::Declared
                    | AccountState::Unknown => return None,
                };

                Some(FreshGuard { address: account.address, kept_owner, supply: self.minted(&account.address) })
            })
            .collect())
    }

    /// The sum of the inflows of `mint` that the postconditions state, which a mint of a kept key may
    /// add to its supply. A sum past `u64` bounds nothing.
    fn minted(&self, mint: &Address) -> u64 {
        let stated = self.conditions.iter().fold(0u128, |sum, condition| match *condition {
            Condition::Inflow { mint: inflow, min, .. } if inflow == *mint => sum.saturating_add(min),
            Condition::Outflow { .. }
            | Condition::Inflow { .. }
            | Condition::NoOtherOutflows { .. }
            | Condition::NoAuthorityChange { .. }
            | Condition::InvokesOnly
            | Condition::Delegates { .. }
            | Condition::NoDelegate { .. }
            | Condition::Closes { .. }
            | Condition::SetsAuthority { .. } => sum,
        });

        u64::try_from(stated).unwrap_or(u64::MAX)
    }
}

pub(crate) fn fresh_holds(
    after: &GuardedAccount<'_>,
    kept_owner: Option<&Address>,
    supply: u64,
    view: &SnapshotView<'_>,
) -> bool {
    if after.closed() {
        return true;
    }

    if is_mint(&after.owner, after.data) {
        let kept = mint_authority(after.data).is_some_and(|key| view.keeps_owner(&key));

        return !kept || u64_at(after.data, SUPPLY.start).is_some_and(|minted| minted <= supply);
    }

    let Some(token) = after.token() else {
        return true;
    };

    let Some(identity) = token.identity() else {
        return false;
    };

    if kept_owner.is_some_and(|kept| *kept != identity.authority) {
        return false;
    }

    if view.keeps_owner(&identity.authority) {
        return token.close_authority() == Some(None)
            && token.delegation().is_some_and(|state| {
                view.delegation_for(identity)
                    .is_ok_and(|requirement| state.meets(requirement.unwrap_or(DelegationState::None)))
            });
    }

    view.owners().all(|owner| {
        associated_token_account(&owner, &identity.mint, &after.owner).is_some_and(|ata| ata != after.address)
    })
}

/// A mint's authority when it names one.
fn mint_authority(data: &[u8]) -> Option<Address> {
    let set = data.get(MINT_AUTHORITY_TAG).is_some_and(|tag| tag != NONE);

    key_at(data, MINT_AUTHORITY).filter(|_| set)
}

pub(crate) fn u64_at(data: &[u8], offset: usize) -> Option<u64> {
    data.get(offset..)?.first_chunk::<8>().map(|bytes| u64::from_le_bytes(*bytes))
}

/// A token account field's offset, which `sdp_intents_spec::token` keeps below 165.
fn offset(at: usize) -> u16 {
    u16::try_from(at).unwrap_or(u16::MAX)
}
