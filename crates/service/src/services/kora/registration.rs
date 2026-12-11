use std::collections::HashSet;
use std::sync::Mutex;

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker;
use sdp_intents_client::json::from_base58;
use sdp_intents_client::message::WireMessage;
use sdp_intents_spec::Address;

use super::refused;
use crate::{Service, ServiceError};

/// The owners that Kora sponsors a registration for. Every policy gives an owner one attempt at each
/// [`Sponsored`] step, and all attempts draw from one budget.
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
    admitted: HashSet<Grant>,
}

/// A transaction that Kora pays the rent of. An Ed25519 owner takes only the open. An owner whose
/// kind stores its key also takes the key account, whose rent is about 0.15 SOL on devnet.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Sponsored {
    Open,
    OwnerKey,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Grant {
    owner: Address,
    step: Sponsored,
}

impl RegistrationBudget {
    pub(super) fn new(sponsorship: Sponsorship, lamports: u64) -> Self {
        Self { sponsorship, remaining: Mutex::new(Remaining { lamports, ..Remaining::default() }) }
    }

    pub(super) async fn admit(&self, service: &Service, setup: &Setup<'_>) -> Result<(), ServiceError> {
        self.sponsorship.covers(setup.owner)?;

        let rent = rent_sysvar(service).await?;
        let costs = RegistrationCosts::read(&rent, &service.cluster)?;
        let fee = setup.message.estimated_fee(0);
        let debit = costs
            .bunker
            .checked_add(costs.book)
            .and_then(|rent| rent.checked_add(costs.lookup))
            .and_then(|rent| rent.checked_add(costs.key_list))
            .and_then(|rent| rent.checked_add(fee))
            .ok_or_else(|| refused("the registration cost overflows"))?;

        self.reserve(Grant { owner: *setup.owner, step: Sponsored::Open }, debit)
    }

    /// Admits the `register_key` transaction `message` of `owner`'s ML-DSA-44 key. Its rent does not
    /// come back, because a key account does not close.
    pub(super) async fn admit_owner_key(
        &self,
        service: &Service,
        message: &WireMessage,
        owner: &Address,
    ) -> Result<(), ServiceError> {
        self.sponsorship.covers(owner)?;

        let rent = rent_sysvar(service).await?;
        let debit = owner_key_rent(&rent)?
            .checked_add(message.estimated_fee(0))
            .ok_or_else(|| refused("the key registration cost overflows"))?;

        self.reserve(Grant { owner: *owner, step: Sponsored::OwnerKey }, debit)
    }

    fn reserve(&self, grant: Grant, debit: u64) -> Result<(), ServiceError> {
        let mut budget = self.remaining.lock().map_err(|_| refused("the registration budget lock failed"))?;
        if budget.admitted.contains(&grant) {
            return Err(refused("the owner already used its sponsored registration grant"));
        }

        budget.lamports = budget
            .lamports
            .checked_sub(debit)
            .ok_or_else(|| refused("the sponsored registration budget is exhausted"))?;
        budget.admitted.insert(grant);

        Ok(())
    }
}

fn owner_key_rent(rent: &[u8]) -> Result<u64, ServiceError> {
    bunker::rent_exempt(rent, bunker::OwnerKeyLayout::<bunker::MlDsa44>::LEN)
        .ok_or_else(|| refused("the Rent sysvar has an invalid price"))
}

pub(super) struct Setup<'a> {
    pub(super) message: &'a WireMessage,
    pub(super) owner: &'a Address,
}

/// The rent that an open costs Kora: the bunker, the vault's book, at most a new one, the default
/// vault's lookup, and the bunker's entry in the owner's key account. That entry costs at most a new
/// Ed25519 key account with one entry, which also counts the account's overhead.
struct RegistrationCosts {
    bunker: u64,
    book: u64,
    lookup: u64,
    key_list: u64,
}

impl RegistrationCosts {
    fn read(rent: &[u8], cluster: &str) -> Result<Self, ServiceError> {
        let price = |len| bunker::rent_exempt(rent, len).ok_or_else(|| refused("the Rent sysvar has an invalid price"));
        let bunker = bunker::opened_bunker_len(cluster).ok_or_else(|| refused("the bunker size is invalid"))?;
        let key_list = bunker::owner_key_len(bunker::OwnerKind::Ed25519, 1)
            .ok_or_else(|| refused("the key account size is invalid"))?;

        Ok(Self {
            bunker: price(bunker)?,
            book: price(bunker::OPENED_BOOK_LEN)?,
            lookup: price(bunker::WALLET_LOOKUP_LEN)?,
            key_list: price(key_list)?,
        })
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
        step_grant(budget, owner, Sponsored::Open, debit)
    }

    fn step_grant(
        budget: &RegistrationBudget,
        owner: &Address,
        step: Sponsored,
        debit: u64,
    ) -> Result<(), ServiceError> {
        budget.sponsorship.covers(owner)?;

        budget.reserve(Grant { owner: *owner, step }, debit)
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
            std::thread::spawn(move || budget.reserve(Grant { owner, step: Sponsored::Open }, 7).is_ok())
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

    /// A post-quantum owner takes one key registration beside its one open, and both draw from the
    /// shared budget.
    #[test]
    fn a_post_quantum_owner_gets_one_key_registration_beside_its_open() {
        let budget = RegistrationBudget::new(any_owner(), 100);

        assert!(step_grant(&budget, &FIRST, Sponsored::OwnerKey, 60).is_ok());
        assert!(step_grant(&budget, &FIRST, Sponsored::OwnerKey, 1).is_err());
        assert!(grant(&budget, &FIRST, 30).is_ok());
        assert!(step_grant(&budget, &SECOND, Sponsored::OwnerKey, 60).is_err());
    }

    /// Devnet's rent: 3,480 lamports a byte-year, two years. The 21,864-byte key account and its
    /// 128-byte header cost 153,064,320 lamports.
    #[test]
    fn the_key_account_rent_is_its_length_at_devnet_prices() {
        let rent = [&3_480u64.to_le_bytes()[..], &2.0f64.to_le_bytes(), &[50]].concat();

        assert_eq!(owner_key_rent(&rent).unwrap(), 153_064_320);
    }

    #[test]
    fn the_open_budget_covers_the_bunker_with_its_default_scope() {
        let rent = [&3_480u64.to_le_bytes()[..], &2.0f64.to_le_bytes(), &[50]].concat();

        assert_eq!(RegistrationCosts::read(&rent, "devnet").unwrap().bunker, 6_646_800);
        assert_eq!(RegistrationCosts::read(&rent, "mainnet").unwrap().bunker, 5_755_920);
    }
}
