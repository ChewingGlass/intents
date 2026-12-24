use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use intents_chain::Freshness;
use intents_check_call::vector::{derive_wallet, VectorPrograms, VectorWallet};
use intents_client::json::{base58, from_base58};
use intents_spec::Address;
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

use crate::requests::wire::WireAddress;
use crate::{Service, ServiceError};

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
    wallets: Vec<WireAddress>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct WalletCard {
    address: String,
    system_wallet: String,
    scope: String,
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
            index: wallet.tail.index,
            migrated,
        })
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Discovered {
    wallets: Vec<WalletCard>,
}

pub(crate) async fn discover(service: &Service, request: Discovery) -> Result<Discovered, ServiceError> {
    let owner = request.scheme.parse_key(&request.owner)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let verifier = request.scheme.verifier(&programs);
    let mut candidates = derive_known(programs, verifier, &owner, request.through)?;
    candidates.extend(request.wallets.iter().map(|WireAddress(wallet)| *wallet));

    let mut seen = HashSet::new();
    candidates.retain(|address| seen.insert(*address));
    if candidates.len() > 100 {
        return Err(refused("one discovery batch can ask for up to 100 addresses"));
    }

    // Another caller can add a migrated wallet, so these do not count against the request's limit.
    if let Ok(address) = <[u8; 32]>::try_from(owner.as_slice()) {
        let migrated = service.vector_wallets.migrated_to(verifier, Address(address));
        candidates.extend(migrated.into_iter().filter(|address| seen.insert(*address)));
    }

    let found = service.chain.accounts(&candidates, Freshness::Uncached).await?;
    let mut wallets = candidates
        .into_iter()
        .zip(found)
        .filter_map(|(address, account)| {
            let account = account?;
            let wallet = VectorWallet::read(programs, address, account.owner, &account.data).ok()?;
            (wallet.verifier == verifier && wallet.key == owner.as_slice() && wallet.tail.scope == VectorScope::Own)
                .then(|| WalletCard::of(wallet, &programs.core))
        })
        .collect::<Result<Vec<_>, _>>()?;

    if let Ok(key) = <[u8; 32]>::try_from(owner.as_slice()) {
        let target = MigrationTarget { verifier, key: Address(key) };
        for card in wallets.iter().filter(|card| card.migrated) {
            if let Some(address) = from_base58(&card.address) {
                service.vector_wallets.confirm_migration(target, address);
            }
        }
    }

    wallets.sort_unstable_by(|a, b| a.address.cmp(&b.address));
    wallets.dedup_by(|a, b| a.address == b.address);
    wallets.sort_by(|a, b| a.scope.cmp(&b.scope).then(a.index.cmp(&b.index)));

    Ok(Discovered { wallets })
}

fn derive_known(
    programs: VectorPrograms,
    verifier: Address,
    owner: &[u8],
    through: u16,
) -> Result<Vec<Address>, ServiceError> {
    if through >= 100 {
        return Err(refused("one discovery batch can ask for up to 100 derived addresses"));
    }

    (0..=through)
        .map(|index| VectorIdentityTail { scope: VectorScope::Own, index })
        .map(|tail| {
            derive_wallet(&programs.core, &verifier, owner, tail).map(|addresses| addresses.vector).map_err(refused)
        })
        .collect()
}
