use std::collections::HashSet;
use std::sync::Mutex;

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker;
use sdp_intents_client::json::from_base58;
use sdp_intents_client::message::WireMessage;
use sdp_intents_spec::Address;

use super::refused;
use crate::{Service, ServiceError};

pub(super) struct RegistrationBudget {
    allowed: HashSet<Address>,
    remaining: Mutex<Remaining>,
}

#[derive(Default)]
struct Remaining {
    lamports: u64,
    admitted: HashSet<Address>,
}

impl RegistrationBudget {
    pub(super) fn new(allowed: HashSet<Address>, lamports: u64) -> Self {
        Self { allowed, remaining: Mutex::new(Remaining { lamports, ..Remaining::default() }) }
    }

    pub(super) async fn admit(&self, service: &Service, setup: &Setup<'_>) -> Result<(), ServiceError> {
        if !self.allowed.contains(setup.owner) {
            return Err(refused("the owner has no grant for sponsored registration"));
        }

        let rent = rent_sysvar(service).await?;
        let costs = RegistrationCosts::read(&rent, setup.opened)?;
        let fee = setup.message.estimated_fee(0);
        let debit = costs
            .bunker
            .checked_add(costs.book)
            .and_then(|rent| rent.checked_add(costs.lookup))
            .and_then(|rent| rent.checked_add(fee))
            .ok_or_else(|| refused("the registration cost overflows"))?;

        self.reserve(setup.owner, debit)
    }

    fn reserve(&self, owner: &Address, debit: u64) -> Result<(), ServiceError> {
        let mut budget = self.remaining.lock().map_err(|_| refused("the registration budget lock failed"))?;
        if budget.admitted.contains(owner) {
            return Err(refused("the owner already used its sponsored registration grant"));
        }

        budget.lamports = budget
            .lamports
            .checked_sub(debit)
            .ok_or_else(|| refused("the sponsored registration budget is exhausted"))?;
        budget.admitted.insert(*owner);

        Ok(())
    }
}

pub(super) struct Setup<'a> {
    pub(super) message: &'a WireMessage,
    pub(super) owner: &'a Address,
    pub(super) opened: bool,
}

/// The rent that a registration costs Kora. An open also writes the vault's book, at most a new one.
struct RegistrationCosts {
    bunker: u64,
    book: u64,
    lookup: u64,
}

impl RegistrationCosts {
    fn read(rent: &[u8], opened: bool) -> Result<Self, ServiceError> {
        let price = |len| bunker::rent_exempt(rent, len).ok_or_else(|| refused("the Rent sysvar has an invalid price"));
        let (bunker, book) = if opened {
            (0, 0)
        } else {
            let len = bunker::bunker_account_len(0).ok_or_else(|| refused("the bunker size is invalid"))?;

            (price(len)?, price(bunker::OPENED_BOOK_LEN)?)
        };

        Ok(Self { bunker, book, lookup: price(bunker::WALLET_LOOKUP_LEN)? })
    }
}

async fn rent_sysvar(service: &Service) -> Result<Vec<u8>, ServiceError> {
    let rent = from_base58("SysvarRent111111111111111111111111111111111")
        .ok_or_else(|| refused("the Rent sysvar address is invalid"))?;
    let owner = from_base58("Sysvar1111111111111111111111111111111111111")
        .ok_or_else(|| refused("the sysvar owner address is invalid"))?;

    service
        .chain
        .accounts(&[rent], Freshness::Live)
        .await?
        .into_iter()
        .next()
        .flatten()
        .filter(|account| account.owner == owner)
        .map(|account| account.data)
        .ok_or_else(|| refused("the RPC did not return the Rent sysvar"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn concurrent_registrations_share_one_budget() {
        let first = Address([1; 32]);
        let second = Address([2; 32]);
        let budget = Arc::new(RegistrationBudget::new(HashSet::from([first, second]), 10));
        let attempts = [first, second, first].map(|owner| {
            let budget = Arc::clone(&budget);
            std::thread::spawn(move || budget.reserve(&owner, 7).is_ok())
        });

        let survivors = attempts.into_iter().map(|attempt| attempt.join().unwrap()).filter(|admitted| *admitted);
        assert_eq!(survivors.count(), 1);
    }

    #[test]
    fn one_owner_cannot_reuse_a_grant() {
        let owner = Address([1; 32]);
        let budget = RegistrationBudget::new(HashSet::from([owner]), 100);

        assert!(budget.reserve(&owner, 5).is_ok());
        assert!(budget.reserve(&owner, 5).is_err());
    }
}
