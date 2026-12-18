use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use intents_check_call::vector::VectorTransaction;
use intents_planner::Instruction;
use intents_spec::Address;

use crate::ServiceError;

use super::refused;

#[derive(Default)]
pub struct VectorStore {
    pending: Mutex<HashMap<String, Pending>>,
    migrated: Mutex<HashMap<MigrationTarget, Vec<Address>>>,
    claimed: Mutex<HashMap<MigrationTarget, Vec<Claim>>>,
}

#[derive(Clone)]
struct Claim {
    wallet: Address,
    saved: Instant,
}

const CLAIM_LIFETIME: Duration = Duration::from_secs(3_600);

/// How long `submit` finds a preview. It is longer than the default lifetime of a text, so the
/// owner can sign at any time in the window.
const PREVIEW_LIFETIME: Duration = Duration::from_secs(180);

const MAX_KEYS: usize = 1_024;
const MAX_WALLETS_PER_KEY: usize = 16;

/// The verifier and key that a Migrate moves a wallet to.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MigrationTarget {
    pub verifier: Address,
    pub key: Address,
}

#[derive(Clone)]
pub(super) struct Pending {
    pub call: VectorTransaction,
    pub relay: bool,
    pub verifier: Address,
    pub vector: Address,
    pub tables: Vec<Address>,
    pub migration: Option<MigrationTarget>,
    /// Permissionless instructions that `submit` places before the signed instructions.
    pub preamble: Vec<Instruction>,
    pub saved: Instant,
}

impl VectorStore {
    pub(super) fn save(&self, key: String, pending: Pending) -> Result<(), ServiceError> {
        let mut held = self.pending.lock().map_err(|_| refused("the Vector preview cache is unavailable"))?;
        held.retain(|_, entry| entry.saved.elapsed() < PREVIEW_LIFETIME);
        if held.len() >= 256 && !held.contains_key(&key) {
            return Err(refused("too many pending Vector previews"));
        }

        held.insert(key, pending);

        Ok(())
    }

    pub(super) fn load(&self, key: &str) -> Result<Pending, ServiceError> {
        self.pending
            .lock()
            .map_err(|_| refused("the Vector preview cache is unavailable"))?
            .get(key)
            .filter(|entry| entry.saved.elapsed() < PREVIEW_LIFETIME)
            .cloned()
            .ok_or_else(|| refused("the Vector preview expired"))
    }

    /// Notes a Migrate that the owner signed and the service built. The target comes from the signed
    /// request, so the wallet is only a candidate until discovery reads the account's own state.
    pub(super) fn claim_migration(&self, to: MigrationTarget, wallet: Address) -> Result<(), ServiceError> {
        let mut claimed = self.claimed.lock().map_err(|_| refused("the Vector migration index is unavailable"))?;
        claimed.retain(|_, wallets| {
            wallets.retain(|claim| claim.saved.elapsed() < CLAIM_LIFETIME);
            !wallets.is_empty()
        });
        let claims = claimed.entry(to).or_default();
        if claims.iter().any(|claim| claim.wallet == wallet) {
            return Ok(());
        }

        if claims.len() >= MAX_WALLETS_PER_KEY {
            return Err(refused("too many pending migrations to this key"));
        }

        claims.push(Claim { wallet, saved: Instant::now() });
        let targets = claimed.len();
        if targets > MAX_KEYS {
            claimed.remove(&to);

            return Err(refused("too many keys have pending migrations"));
        }

        Ok(())
    }

    /// Records a wallet whose account state names `to` after discovery read it onchain.
    pub(super) fn confirm_migration(&self, to: MigrationTarget, wallet: Address) -> Result<(), ServiceError> {
        let mut moved = self.migrated.lock().map_err(|_| refused("the Vector migration index is unavailable"))?;
        if moved.len() >= MAX_KEYS && !moved.contains_key(&to) {
            return Err(refused("the Vector migration index holds the most keys it can"));
        }

        let wallets = moved.entry(to).or_default();
        if wallets.contains(&wallet) {
            return Ok(());
        }

        if wallets.len() >= MAX_WALLETS_PER_KEY {
            return Err(refused("the Vector migration index holds the most wallets that one key can have"));
        }

        wallets.push(wallet);

        Ok(())
    }

    /// The confirmed wallets, then the pending claims. Discovery lists a claim only when the account
    /// confirms it.
    pub(super) fn migrated_to(&self, verifier: Address, key: Address) -> Vec<Address> {
        let target = MigrationTarget { verifier, key };
        let confirmed = self.migrated.lock().ok().and_then(|moved| moved.get(&target).cloned()).unwrap_or_default();
        let claimed = self
            .claimed
            .lock()
            .ok()
            .and_then(|claimed| claimed.get(&target).cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|claim| claim.saved.elapsed() < CLAIM_LIFETIME)
            .map(|claim| claim.wallet);

        confirmed.into_iter().chain(claimed).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(byte: u8) -> MigrationTarget {
        MigrationTarget { verifier: Address([1; 32]), key: Address([byte; 32]) }
    }

    #[test]
    fn a_claim_lists_a_candidate_and_a_confirmation_keeps_it() {
        let store = VectorStore::default();
        store.claim_migration(target(2), Address([9; 32])).unwrap();
        store.confirm_migration(target(2), Address([9; 32])).unwrap();

        assert!(store.migrated_to(Address([1; 32]), Address([2; 32])).contains(&Address([9; 32])));
    }

    #[test]
    fn the_index_refuses_a_key_past_its_limit() {
        let store = VectorStore::default();
        for index in 0..MAX_KEYS {
            let byte = u8::try_from(index % 256).unwrap();
            let key = MigrationTarget {
                verifier: Address([byte; 32]),
                key: Address([u8::try_from(index / 256).unwrap(); 32]),
            };
            store.confirm_migration(key, Address([9; 32])).unwrap();
        }

        assert!(store.confirm_migration(target(200), Address([9; 32])).is_err());
    }

    #[test]
    fn a_key_refuses_a_wallet_past_its_limit() {
        let store = VectorStore::default();
        for index in 0..MAX_WALLETS_PER_KEY {
            store.confirm_migration(target(2), Address([u8::try_from(index).unwrap(); 32])).unwrap();
        }

        assert!(store.confirm_migration(target(2), Address([200; 32])).is_err());
    }
}
