use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_check_call::vector::{derive_wallet, VectorPrograms, VectorWallet};
use sdp_intents_client::json::{base58, from_base58};
use sdp_intents_spec::vector_identity::{VectorIdentityTail, VectorScope};
use sdp_intents_spec::Address;

use crate::{Service, ServiceError};

use super::execution::ScopeKind;
use super::refused;
use super::scheme::Scheme;
use super::state::MigrationTarget;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Discovery {
    owner: String,
    #[serde(default)]
    scheme: Scheme,
    through: u16,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    wallets: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WalletCard {
    address: String,
    system_wallet: String,
    scope: String,
    scope_kind: ScopeKind,
    index: u16,
    migrated: bool,
}

impl WalletCard {
    fn of(wallet: VectorWallet<'_>, core: &Address) -> Result<Self, ServiceError> {
        let migrated = wallet.migrated(core).map_err(refused)?;
        Ok(Self {
            address: base58(&wallet.addresses.vector),
            system_wallet: base58(&wallet.addresses.system),
            scope: base58(&wallet.scope_address().map_err(refused)?),
            scope_kind: ScopeKind::of(&wallet.tail.scope),
            index: wallet.tail.index,
            migrated,
        })
    }
}

pub(crate) async fn discover(service: &Service, request: Discovery) -> Result<Value, ServiceError> {
    let owner = request.scheme.parse_key(&request.owner)?;
    let shared = request.scopes.iter().map(|text| {
        from_base58(text)
            .filter(|scope| *scope != Address::default())
            .map(VectorScope::Shared)
            .ok_or_else(|| refused("invalid scope"))
    });
    let scopes: HashSet<_> = shared.chain([Ok(VectorScope::Own)]).collect::<Result<_, _>>()?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let verifier = request.scheme.verifier(&programs);
    let mut candidates = derive_known(programs, verifier, &owner, &scopes, request.through)?;
    candidates.extend(
        request
            .wallets
            .iter()
            .map(|text| from_base58(text).ok_or_else(|| refused("invalid wallet")))
            .collect::<Result<Vec<_>, _>>()?,
    );
    if let Ok(address) = <[u8; 32]>::try_from(owner.as_slice()) {
        candidates.extend(service.vector_wallets.migrated_to(verifier, Address(address)));
    }

    let mut seen = HashSet::new();
    candidates.retain(|address| seen.insert(*address));
    if candidates.len() > 100 {
        return Err(refused("one discovery batch can ask for up to 100 addresses"));
    }

    let found = service.chain.accounts(&candidates, Freshness::Uncached).await?;
    let mut wallets = candidates
        .into_iter()
        .zip(found)
        .filter_map(|(address, account)| {
            let account = account?;
            let wallet = VectorWallet::read(programs, address, account.owner, &account.data).ok()?;
            (wallet.verifier == verifier && wallet.key == owner.as_slice() && in_scope(&wallet, &scopes))
                .then(|| WalletCard::of(wallet, &programs.core))
        })
        .collect::<Result<Vec<_>, _>>()?;

    if let Ok(key) = <[u8; 32]>::try_from(owner.as_slice()) {
        let target = MigrationTarget { verifier, key: Address(key) };
        for card in wallets.iter().filter(|card| card.migrated) {
            if let Some(address) = from_base58(&card.address) {
                service.vector_wallets.confirm_migration(target, address)?;
            }
        }
    }

    wallets.sort_unstable_by(|a, b| a.address.cmp(&b.address));
    wallets.dedup_by(|a, b| a.address == b.address);
    wallets.sort_by(|a, b| a.scope.cmp(&b.scope).then(a.index.cmp(&b.index)));

    Ok(json!({ "wallets": wallets }))
}

/// A wallet lists only under its own scope or a scope that the request names, so a wallet that a
/// third party scoped never reaches the caller through a recorded migration or the `wallets` list.
fn in_scope(wallet: &VectorWallet<'_>, scopes: &HashSet<VectorScope>) -> bool {
    scopes.contains(&wallet.tail.scope)
}

fn derive_known(
    programs: VectorPrograms,
    verifier: Address,
    owner: &[u8],
    scopes: &HashSet<VectorScope>,
    through: u16,
) -> Result<Vec<Address>, ServiceError> {
    let count = usize::from(through).saturating_add(1).saturating_mul(scopes.len());
    if count > 100 {
        return Err(refused("one discovery batch can ask for up to 100 derived addresses"));
    }

    scopes
        .iter()
        .flat_map(|scope| (0..=through).map(move |index| VectorIdentityTail { scope: *scope, index }))
        .map(|tail| {
            derive_wallet(&programs.core, &verifier, owner, tail).map(|addresses| addresses.vector).map_err(refused)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use sdp_intents_check_call::vector::VectorAddresses;

    use super::*;

    fn wallet(scope: VectorScope) -> VectorWallet<'static> {
        let addresses = VectorAddresses { vector: Address([1; 32]), system: Address([2; 32]) };

        VectorWallet {
            addresses,
            verifier: Address([3; 32]),
            key: &[4; 32],
            tail: VectorIdentityTail { scope, index: 0 },
            nonce: [5; 32],
        }
    }

    #[test]
    fn a_wallet_lists_only_under_an_own_or_requested_scope() {
        let requested = Address([7; 32]);
        let scopes = HashSet::from([VectorScope::Own, VectorScope::Shared(requested)]);

        assert!(in_scope(&wallet(VectorScope::Own), &scopes));
        assert!(in_scope(&wallet(VectorScope::Shared(requested)), &scopes));
        assert!(!in_scope(&wallet(VectorScope::Shared(Address([8; 32]))), &scopes));
    }
}
