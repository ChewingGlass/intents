use std::collections::HashSet;
use std::sync::Mutex;

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker;
use sdp_intents_client::json::from_base58;
use sdp_intents_client::message::WireMessage;
use sdp_intents_spec::Address;

use super::refused;
use crate::{Service, ServiceError};

/// The owners that Kora sponsors a registration for. Every policy gives an owner one attempt, and all
/// attempts draw from one budget.
pub enum Sponsorship {
    None,
    Listed(HashSet<Address>),
    AnyOwner(Devnet),
}

impl Sponsorship {
    fn covers(&self, owner: &Address) -> Result<(), ServiceError> {
        let covered = match self {
            Self::None => false,
            Self::Listed(owners) => owners.contains(owner),
            Self::AnyOwner(Devnet(())) => true,
        };

        covered.then_some(()).ok_or_else(|| refused("the owner has no grant for sponsored registration"))
    }
}

/// Proof that the service runs against devnet. Only [`Devnet::check`] makes one.
pub struct Devnet(());

impl Devnet {
    pub fn check(cluster_flag: &str, rpc_genesis_hash: &Address) -> Result<Self, String> {
        if cluster_flag != "devnet" || *rpc_genesis_hash != sdp_intents_spec::cluster::DEVNET {
            return Err(
                "sponsorship of any owner needs `--cluster devnet` and an RPC with the devnet genesis hash".to_owned()
            );
        }

        Ok(Self(()))
    }
}

pub(super) struct RegistrationBudget {
    sponsorship: Sponsorship,
    remaining: Mutex<Remaining>,
}

#[derive(Default)]
struct Remaining {
    lamports: u64,
    admitted: HashSet<Address>,
}

impl RegistrationBudget {
    pub(super) fn new(sponsorship: Sponsorship, lamports: u64) -> Self {
        Self { sponsorship, remaining: Mutex::new(Remaining { lamports, ..Remaining::default() }) }
    }

    pub(super) async fn admit(&self, service: &Service, setup: &Setup<'_>) -> Result<(), ServiceError> {
        self.sponsorship.covers(setup.owner)?;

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

    use sdp_intents_spec::cluster::{DEVNET, MAINNET};

    use super::*;

    const FIRST: Address = Address([1; 32]);
    const SECOND: Address = Address([2; 32]);

    fn grant(budget: &RegistrationBudget, owner: &Address, debit: u64) -> Result<(), ServiceError> {
        budget.sponsorship.covers(owner)?;

        budget.reserve(owner, debit)
    }

    fn any_owner() -> Sponsorship {
        Sponsorship::AnyOwner(Devnet::check("devnet", &DEVNET).unwrap())
    }

    #[test]
    fn no_sponsorship_covers_no_owner() {
        let budget = RegistrationBudget::new(Sponsorship::None, 100);

        assert!(grant(&budget, &FIRST, 5).is_err());
    }

    #[test]
    fn a_listed_sponsorship_covers_only_its_owners() {
        let budget = RegistrationBudget::new(Sponsorship::Listed(HashSet::from([FIRST])), 100);

        assert!(grant(&budget, &SECOND, 5).is_err());
        assert!(grant(&budget, &FIRST, 5).is_ok());
    }

    #[test]
    fn any_owner_sponsorship_covers_each_new_owner_once() {
        let budget = RegistrationBudget::new(any_owner(), 100);

        assert!(grant(&budget, &FIRST, 5).is_ok());
        assert!(grant(&budget, &SECOND, 5).is_ok());
        assert!(grant(&budget, &FIRST, 5).is_err());
    }

    #[test]
    fn any_owner_sponsorship_stops_when_the_budget_runs_out() {
        let budget = RegistrationBudget::new(any_owner(), 10);

        assert!(grant(&budget, &FIRST, 7).is_ok());
        assert!(grant(&budget, &SECOND, 7).is_err());
    }

    #[test]
    fn any_owner_sponsorship_needs_devnet_by_name_and_genesis_hash() {
        assert!(Devnet::check("mainnet", &MAINNET).is_err());
        assert!(Devnet::check("devnet", &MAINNET).is_err());
        assert!(Devnet::check("mainnet", &DEVNET).is_err());
        assert!(Devnet::check("devnet", &DEVNET).is_ok());
    }

    #[test]
    fn concurrent_registrations_share_one_budget() {
        let budget = Arc::new(RegistrationBudget::new(Sponsorship::Listed(HashSet::from([FIRST, SECOND])), 10));
        let attempts = [FIRST, SECOND, FIRST].map(|owner| {
            let budget = Arc::clone(&budget);
            std::thread::spawn(move || budget.reserve(&owner, 7).is_ok())
        });

        let survivors = attempts.into_iter().map(|attempt| attempt.join().unwrap()).filter(|admitted| *admitted);
        assert_eq!(survivors.count(), 1);
    }

    #[test]
    fn one_owner_cannot_reuse_a_grant() {
        let budget = RegistrationBudget::new(Sponsorship::Listed(HashSet::from([FIRST])), 100);

        assert!(grant(&budget, &FIRST, 5).is_ok());
        assert!(grant(&budget, &FIRST, 5).is_err());
    }
}
