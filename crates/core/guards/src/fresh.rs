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

use alloc::boxed::Box;

use intents_engine::associated_token_account;
use intents_engine::token::{Mint, OWNER, SUPPLY};
use intents_spec::Address;

use crate::guards::{field, inflows, Classified, GuardInputs, GuardedAccount};
use crate::kinds::{key_at, AccountState};
use crate::snapshot::{Check, Snapshot};
use crate::GuardError;

impl GuardInputs<'_> {
    /// A mint whose authority is a kept key before the span ends with a supply of at most its supply
    /// before and the inflows of the mint that the postconditions state.
    pub(crate) fn write_supply_guard(
        &self,
        snapshot: &mut Snapshot,
        classified: &Classified<'_>,
    ) -> Result<(), GuardError> {
        let account = classified.account;
        if classified.state != AccountState::Mint {
            return Ok(());
        }

        let mint = Mint::parse(account.owner, account.data).ok_or(GuardError::Violated)?;
        let authority = mint.mint_authority().ok_or(GuardError::Violated)?;
        if !authority.is_some_and(|key| self.owners.contains(&key)) {
            return Ok(());
        }

        let before = mint.supply().ok_or(GuardError::Violated)?;
        let max = before.saturating_add(self.minted(account.address));

        snapshot.push(classified.at, Check::TokenAtMost { offset: field(SUPPLY)?.start, max });

        Ok(())
    }

    /// The guard of an account that holds nothing before the span. An inflow's new account has its
    /// own guard, which pins its owner. A blank token account of a kept key keeps that owner.
    pub(crate) fn write_fresh_guard(
        &self,
        snapshot: &mut Snapshot,
        classified: &Classified<'_>,
        inflow_target: bool,
    ) -> Result<(), GuardError> {
        let account = classified.account;
        let kept_owner = match classified.state {
            AccountState::Absent | AccountState::Wallet => None,
            AccountState::Token { blank: true } => {
                key_at(account.data, field(OWNER)?.start).filter(|owner| self.owners.contains(owner))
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
            | AccountState::Unknown => return Ok(()),
        };

        if inflow_target {
            return Ok(());
        }

        snapshot.push(
            classified.at,
            Check::FreshAccount { kept_owner: kept_owner.map(Box::new), supply: self.minted(account.address) },
        );

        Ok(())
    }

    /// The sum of the inflows of `mint` that the postconditions state, which a mint of a kept key may
    /// add to its supply. A sum past `u64` bounds nothing.
    fn minted(&self, mint: &Address) -> u64 {
        let stated = inflows(&self.conditions)
            .filter(|inflow| inflow.mint == mint)
            .fold(0u128, |sum, inflow| sum.saturating_add(inflow.amount));

        u64::try_from(stated).unwrap_or(u64::MAX)
    }
}

pub(crate) fn fresh_holds(
    after: &GuardedAccount<'_>,
    kept_owner: Option<&Address>,
    supply: u64,
    snapshot: &Snapshot,
) -> bool {
    if after.closed() {
        return true;
    }

    if let Some(mint) = Mint::parse(after.owner, after.data) {
        let Some(authority) = mint.mint_authority() else { return false };
        let kept = authority.is_some_and(|key| snapshot.owners().contains(&key));

        return !kept || mint.supply().is_some_and(|minted| minted <= supply);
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

    if snapshot.owners().contains(&identity.authority) {
        return token.close_authority() == Some(None)
            && token.delegation().is_some_and(|state| state.meets(snapshot.delegation_for(identity)));
    }

    snapshot.owners().iter().all(|owner| {
        associated_token_account(owner, &identity.mint, after.owner).is_some_and(|ata| ata != *after.address)
    })
}

pub(crate) fn u64_at(data: &[u8], offset: usize) -> Option<u64> {
    data.get(offset..)?.first_chunk::<8>().map(|bytes| u64::from_le_bytes(*bytes))
}
