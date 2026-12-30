use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use intents_check_call::vector::VectorTransaction;
use intents_planner::{Instruction, Transaction};
use intents_spec::Address;

use crate::{ErrorCode, ServiceError};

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

/// The previews that the store keeps for all callers. Any caller can prepare for any wallet, so a
/// limit for each wallet would let a caller drop the owner's preview. One limit for all makes that
/// caller send this many prepares while the owner signs.
const MAX_PREVIEWS: usize = 4_096;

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
    /// Transactions that the fee payer signs and lands before the text's transaction.
    pub setup: Vec<Transaction>,
    pub saved: Instant,
}

/// The migration index is a cache of candidates. A full index drops the new wallet, and no request
/// fails, because `discover` also takes the wallet's address from the caller.
impl VectorStore {
    /// Saves a preview. A full store drops its oldest preview, so no caller can block another.
    pub(super) fn save(&self, key: String, pending: Pending) -> Result<(), ServiceError> {
        let mut held = self.pending.lock().map_err(|_| refused("the Vector preview cache is unavailable"))?;
        held.retain(|_, entry| entry.saved.elapsed() < PREVIEW_LIFETIME);

        if held.len() >= MAX_PREVIEWS {
            let oldest = held.iter().min_by_key(|(_, entry)| entry.saved).map(|(key, _)| key.clone());
            oldest.and_then(|key| held.remove(&key));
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
            .ok_or_else(|| ServiceError::refused(ErrorCode::PreviewExpired, "the Vector preview expired"))
    }

    /// Notes a Migrate that the owner signed and the service built. The target comes from the signed
    /// request, so the wallet is only a candidate until discovery reads the account's own state.
    pub(super) fn claim_migration(&self, to: MigrationTarget, wallet: Address) {
        let Ok(mut claimed) = self.claimed.lock() else { return };
        claimed.retain(|_, wallets| {
            wallets.retain(|claim| claim.saved.elapsed() < CLAIM_LIFETIME);
            !wallets.is_empty()
        });

        if claimed.len() >= MAX_KEYS && !claimed.contains_key(&to) {
            return;
        }

        let claims = claimed.entry(to).or_default();
        if claims.len() < MAX_WALLETS_PER_KEY && claims.iter().all(|claim| claim.wallet != wallet) {
            claims.push(Claim { wallet, saved: Instant::now() });
        }
    }

    /// Records a wallet whose account state names `to` after discovery read it onchain.
    pub(super) fn confirm_migration(&self, to: MigrationTarget, wallet: Address) {
        let Ok(mut moved) = self.migrated.lock() else { return };
        if moved.len() >= MAX_KEYS && !moved.contains_key(&to) {
            return;
        }

        let wallets = moved.entry(to).or_default();
        if wallets.len() < MAX_WALLETS_PER_KEY && !wallets.contains(&wallet) {
            wallets.push(wallet);
        }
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
    use intents_check_call::vector::{SignatureSlot, SignedTextParts};
    use intents_planner::{Budget, Transaction};

    use super::*;

    fn preview() -> Pending {
        let zero = Address([0; 32]);
        let transaction = Transaction {
            fee_payer: zero,
            instructions: Vec::new(),
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };
        let call = VectorTransaction {
            transaction,
            text: SignedTextParts { registry: String::new(), signed: String::new() },
            key: Vec::new(),
            nonce: [0; 32],
            lane: None,
            new_signers: Vec::new(),
            signature: SignatureSlot::Inline,
        };

        Pending {
            call,
            relay: false,
            verifier: zero,
            vector: zero,
            tables: Vec::new(),
            migration: None,
            preamble: Vec::new(),
            setup: Vec::new(),
            saved: Instant::now(),
        }
    }

    fn target(byte: u8) -> MigrationTarget {
        MigrationTarget { verifier: Address([1; 32]), key: Address([byte; 32]) }
    }

    #[test]
    fn a_claim_lists_a_candidate_and_a_confirmation_keeps_it() {
        let store = VectorStore::default();
        store.claim_migration(target(2), Address([9; 32]));
        store.confirm_migration(target(2), Address([9; 32]));

        assert!(store.migrated_to(Address([1; 32]), Address([2; 32])).contains(&Address([9; 32])));
    }

    #[test]
    fn a_full_index_drops_a_new_key() {
        let store = VectorStore::default();
        for index in 0..MAX_KEYS {
            let byte = u8::try_from(index % 256).unwrap();
            let key = MigrationTarget {
                verifier: Address([byte; 32]),
                key: Address([u8::try_from(index / 256).unwrap(); 32]),
            };
            store.confirm_migration(key, Address([9; 32]));
            store.claim_migration(key, Address([9; 32]));
        }

        store.confirm_migration(target(200), Address([9; 32]));
        store.claim_migration(target(200), Address([9; 32]));
        assert!(store.migrated_to(target(200).verifier, target(200).key).is_empty());
    }

    #[test]
    fn a_full_key_drops_a_new_wallet() {
        let store = VectorStore::default();
        for index in 0..MAX_WALLETS_PER_KEY {
            store.confirm_migration(target(2), Address([u8::try_from(index).unwrap(); 32]));
        }

        store.confirm_migration(target(2), Address([200; 32]));
        assert_eq!(store.migrated_to(target(2).verifier, target(2).key).len(), MAX_WALLETS_PER_KEY);
    }

    /// The first `MAX_PREVIEWS` saves fill the store. The next one drops the oldest preview alone.
    #[test]
    fn a_full_store_drops_its_oldest_preview() {
        let store = VectorStore::default();
        for index in 0..=MAX_PREVIEWS {
            store.save(index.to_string(), preview()).unwrap();
        }

        assert!(store.load("0").is_err());
        assert!(store.load("1").is_ok());
        assert!(store.load(&MAX_PREVIEWS.to_string()).is_ok());
    }
}
