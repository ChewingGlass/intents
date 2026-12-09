use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, OwnerKind, BUNKER_PROGRAM};
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_planner::Account;
use sdp_intents_spec::Address;

use super::{Execution, Relay};
use crate::owner_signature::{OwnerKey, SignedText};
use crate::requests::wallets::{CreateWallet, WalletPayers};
use crate::{Service, ServiceError};

pub(super) struct Identity {
    pub owner: Address,
    pub owner_key: OwnerKey,
    pub nonces: bunker::BunkerNonces,
    pub maximum: bunker::MessageAge,
    /// The bunker account's data, which holds its scope.
    pub state: Vec<u8>,
}

/// The owner of each vault that the service has seen. A vault is a program address of its owner,
/// so the pair never changes, and a later request reads the lookup and the bunker in one call.
#[derive(Default)]
pub struct BunkerOwners {
    by_vault: Mutex<HashMap<Address, Address>>,
}

/// Past this many vaults, the service forgets them all and learns each again.
const MAX_KEPT_OWNERS: usize = 10_000;

impl BunkerOwners {
    fn get(&self, vault: &Address) -> Option<Address> {
        self.by_vault.lock().ok()?.get(vault).copied()
    }

    fn keep(&self, vault: Address, owner: Address) {
        let Ok(mut by_vault) = self.by_vault.lock() else { return };

        if by_vault.len() >= MAX_KEPT_OWNERS {
            by_vault.clear();
        }

        by_vault.insert(vault, owner);
    }
}

/// A transaction that the service did not send can move a lane within the cache's `max_age`. The
/// owner signs the lane's nonce, so the reads of the lookup and the bunker's account are uncached.
pub(super) async fn identity(service: &Service, vault: &str) -> Result<Identity, ServiceError> {
    let vault =
        from_base58(vault).ok_or_else(|| ServiceError::invalid_request("wallet.address is not a base58 address"))?;
    let lookup_address = bunker::wallet_lookup_address(&vault).map_err(refused)?;
    let known_owner = service.bunker_owners.get(&vault);
    let known_bunker = known_owner.map(|owner| bunker::addresses(&owner).map(|addresses| addresses.bunker));
    let known_bunker = known_bunker.transpose().map_err(refused)?;
    let reads: Vec<Address> = std::iter::once(lookup_address).chain(known_bunker).collect();
    let found = service.chain.accounts(&reads, Freshness::Uncached).await?;
    let lookup = found
        .first()
        .and_then(Option::as_ref)
        .filter(|account| account.owner == BUNKER_PROGRAM)
        .ok_or_else(|| refused("the vault has no registered bunker wallet lookup"))?;
    let owner = bunker::wallet_lookup_owner(&lookup.data).ok_or_else(|| refused("the wallet lookup is invalid"))?;
    let addresses = bunker::addresses(&owner).map_err(refused)?;

    if addresses.vault != vault {
        return Err(refused("the wallet lookup belongs to another vault"));
    }

    let bunker_state = match (known_owner == Some(owner), found.get(1)) {
        (true, Some(account)) => account.clone(),
        _ => service.chain.accounts(&[addresses.bunker], Freshness::Uncached).await?.into_iter().next().flatten(),
    };
    let control = bunker_state
        .as_ref()
        .filter(|account| account.owner == BUNKER_PROGRAM)
        .ok_or_else(|| refused("the wallet has no bunker state"))?;
    service.bunker_owners.keep(vault, owner);

    if bunker::bunker_owner(&control.data) != Some(owner) {
        return Err(refused("the bunker state names another owner"));
    }

    let nonces = bunker::nonces(&control.data).ok_or_else(|| refused("the bunker's nonces are invalid"))?;

    let maximum = sdp_intents_client::bunker::wallet_maximum(&lookup.data)
        .ok_or_else(|| refused("the wallet policy is invalid"))?;

    let kind =
        bunker::bunker_owner_kind(&control.data).ok_or_else(|| refused("the bunker names an unknown owner kind"))?;
    let owner_key = owner_key(service, owner, kind).await?;

    Ok(Identity { owner, owner_key, nonces, maximum, state: control.data.clone() })
}

/// The owner of `kind`. Only an ML-DSA-44 owner costs a read: its key account.
async fn owner_key(service: &Service, owner: Address, kind: OwnerKind) -> Result<OwnerKey, ServiceError> {
    let key_account = match kind {
        OwnerKind::Ed25519 => None,
        OwnerKind::MlDsa44 => {
            let address = bunker::owner_key_address::<bunker::MlDsa44>(&owner).map_err(refused)?;

            service.chain.accounts(&[address], Freshness::Live).await?.into_iter().next().flatten()
        }
    };

    OwnerKey::read(kind, owner, key_account.as_ref()).map_err(refused)
}

pub(crate) async fn create(service: &Service, body: CreateWallet) -> Result<Value, ServiceError> {
    let CreateWallet::Bunker { owner, owner_kind, execution, payers, signature, signed_form } = body;
    let payer = setup_payer(service, execution, payers.as_ref())?;

    let owner = from_base58(&owner).ok_or_else(|| ServiceError::invalid_request("owner is not a base58 address"))?;
    let addresses = bunker::addresses(&owner).map_err(refused)?;
    let wallet = json!({ "address": base58(&addresses.vault), "type": "bunker" });
    let lookup_address = bunker::wallet_lookup_address(&addresses.vault).map_err(refused)?;
    let found = service.chain.accounts(&[lookup_address, addresses.bunker], Freshness::Live).await?;
    let state = registration(&owner, &found)?;
    if state == Registration::Ready {
        return Ok(json!({ "wallet": wallet, "signature": null, "transaction": null, "openText": null }));
    }

    let open_text = bunker::open_text(&owner, &service.cluster).map_err(refused)?;
    let signed = signature.map(|signature| SignedText::read(&signature, signed_form.as_ref())).transpose()?;
    let open = match (state, &signed) {
        (Registration::BunkerMissing, None) => {
            return Ok(json!({ "wallet": wallet, "signature": null, "transaction": null, "openText": open_text }));
        }
        (Registration::BunkerMissing, Some(signed)) => {
            let kind =
                OwnerKind::try_from(owner_kind).map_err(|_| ServiceError::invalid_request("ownerKind is 0 or 1"))?;
            let key = owner_key(service, owner, kind).await?;
            let signature = signed
                .verified(&key, &open_text, "the signature is not the owner's signature of the open text")
                .map_err(refused)?;

            Some(bunker::SignedOpen { kind, signature })
        }
        (Registration::LookupMissing | Registration::Ready, _) => None,
    };

    let setup = setup_transaction(service, payer, &owner, open.as_ref(), execution).await?;
    let result = match execution {
        Execution::Wallet => SetupResult {
            signature: None,
            transaction: Some(json!({
                "version": setup.message.version().json(),
                "messageBytes": base64(setup.message.bytes()),
                "lastValidBlockHeight": setup.last_valid_block_height.to_string(),
                "presigned": [],
            })),
        },
        Execution::Relay { .. } => SetupResult {
            signature: Some(crate::kora::register_wallet(service, &setup.message, &owner, open.as_ref()).await?),
            transaction: None,
        },
    };

    if let Some(signature) = &result.signature {
        let registered = service
            .chain
            .accounts(&[lookup_address, addresses.bunker], Freshness::Uncached)
            .await
            .map_err(|error| ServiceError::confirmed_read(signature, error))?;
        if registration(&owner, &registered)? != Registration::Ready {
            return Err(refused("the confirmed registration has no wallet accounts"));
        }
    }

    Ok(json!({ "wallet": wallet, "signature": result.signature, "transaction": result.transaction, "openText": null }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Registration {
    Ready,
    LookupMissing,
    BunkerMissing,
}

fn registration(owner: &Address, found: &[Option<Account>]) -> Result<Registration, ServiceError> {
    let [lookup, control] = found else { return Err(refused("the RPC returned another account count")) };
    if control
        .as_ref()
        .is_some_and(|control| control.owner != BUNKER_PROGRAM || bunker::bunker_owner(&control.data) != Some(*owner))
    {
        return Err(refused("the existing bunker state is invalid"));
    }

    match (lookup, control) {
        (Some(lookup), Some(_)) => {
            if lookup.owner != BUNKER_PROGRAM || bunker::wallet_lookup_owner(&lookup.data) != Some(*owner) {
                return Err(refused("the existing wallet lookup is invalid"));
            }

            Ok(Registration::Ready)
        }
        (Some(_), None) => Err(refused("the wallet lookup has no bunker state")),
        (None, Some(_)) => Ok(Registration::LookupMissing),
        (None, None) => Ok(Registration::BunkerMissing),
    }
}

struct SetupResult {
    signature: Option<String>,
    transaction: Option<Value>,
}

struct WalletSetup {
    message: WireMessage,
    last_valid_block_height: u64,
}

async fn setup_transaction(
    service: &Service,
    payer: Address,
    owner: &Address,
    open: Option<&bunker::SignedOpen<'_>>,
    execution: Execution,
) -> Result<WalletSetup, ServiceError> {
    let transaction = bunker::wallet_registration_transaction(payer, owner, open).map_err(refused)?;
    let recent = execution.recent_blockhash(&service.chain).await?;
    let message = WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(refused)?;

    Ok(WalletSetup { message, last_valid_block_height: recent.last_valid_block_height })
}

fn setup_payer(
    service: &Service,
    execution: Execution,
    payers: Option<&WalletPayers>,
) -> Result<Address, ServiceError> {
    match execution {
        Execution::Wallet => payers
            .and_then(|payers| from_base58(&payers.fee))
            .ok_or_else(|| ServiceError::invalid_request("wallet setup requires payers.fee or relay execution")),
        Execution::Relay { relay: Relay::LocalKora } => {
            let payer = service
                .bunker_relay
                .as_ref()
                .ok_or_else(|| ServiceError::not_found("relayDisabled", "local-kora is unavailable"))?
                .payer();
            if payers.is_some_and(|payers| from_base58(&payers.fee) != Some(payer)) {
                return Err(ServiceError::invalid_request("payers.fee conflicts with the selected relay"));
            }

            Ok(payer)
        }
    }
}

fn refused(error: impl core::fmt::Display) -> ServiceError {
    ServiceError::refused("wallet", error.to_string())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use base64::Engine as _;
    use serde_json::json;
    use solana_rpc_client_api::request::RpcRequest;

    use sdp_intents_registry_client::account_discriminator;

    use super::*;

    const OWNER: Address = Address([3; 32]);
    /// Lane 0's value, after the discriminator and the header's owner, mode and epoch.
    const LANE_ZERO_OFFSET: usize = 8 + 66;

    fn lookup() -> Vec<u8> {
        [account_discriminator("WalletLookupV1").as_slice(), &[1], &OWNER.0, &[255], &[0; 6]].concat()
    }

    fn bunker_account(lane_zero: [u8; 32]) -> Vec<u8> {
        let mut data = vec![0; bunker::bunker_account_len(0).unwrap()];
        data[..8].copy_from_slice(&account_discriminator(bunker::BUNKER_ACCOUNT));
        data[8..40].copy_from_slice(&OWNER.0);
        data[LANE_ZERO_OFFSET..LANE_ZERO_OFFSET + 32].copy_from_slice(&lane_zero);

        data
    }

    fn answer(accounts: &[Vec<u8>]) -> Value {
        let account = |data: &Vec<u8>| {
            let data = base64::engine::general_purpose::STANDARD.encode(data);

            json!({ "lamports": 1, "data": [data, "base64"], "owner": base58(&BUNKER_PROGRAM), "executable": false, "rentEpoch": 0 })
        };

        json!({ "context": { "slot": 5 }, "value": accounts.iter().map(account).collect::<Vec<_>>() })
    }

    /// The payer's wallet sends a text, which moves lane 0, between two plans. The cache holds the
    /// bunker's account for a minute, and the second plan still reads the new nonce.
    #[tokio::test]
    async fn a_plan_reads_the_nonce_that_another_send_moved() {
        let (before, after) = ([0; 32], [7; 32]);
        let mocks = [
            (RpcRequest::GetMultipleAccounts, answer(&[lookup()])),
            (RpcRequest::GetMultipleAccounts, answer(&[bunker_account(before)])),
            (RpcRequest::GetMultipleAccounts, answer(&[lookup(), bunker_account(after)])),
        ];
        let service = crate::tests::service_with_max_age(mocks.into_iter().collect(), Duration::from_secs(60));
        let vault = base58(&bunker::addresses(&OWNER).unwrap().vault);

        let first = identity(&service, &vault).await.unwrap();
        let second = identity(&service, &vault).await.unwrap();

        assert_eq!(first.nonces.lanes[0], before);
        assert_eq!(second.nonces.lanes[0], after);
        assert_eq!(service.chain.calls().get_multiple_accounts, 3);
    }

    fn missing() -> Value {
        json!({ "context": { "slot": 5 }, "value": [null, null] })
    }

    fn setup(owner: &Address, signature: Option<String>) -> CreateWallet {
        CreateWallet::Bunker {
            owner: base58(owner),
            owner_kind: 0,
            execution: Execution::Wallet,
            payers: Some(WalletPayers { fee: base58(&Address([9; 32])) }),
            signature,
            signed_form: None,
        }
    }

    /// A bunker that is not open answers its open text first. Only the owner's signature of that
    /// text builds the open.
    #[tokio::test]
    async fn an_open_needs_the_owners_signature_of_the_open_text() {
        use solana_keypair::Keypair;
        use solana_signer::Signer as _;

        let owner = Keypair::new();
        let address = Address(owner.pubkey().to_bytes());
        let mocks = [missing(), missing(), missing()].map(|answer| (RpcRequest::GetMultipleAccounts, answer));
        let service = crate::tests::service_with(mocks.into_iter().collect());

        let asked = create(&service, setup(&address, None)).await.unwrap();
        let text = bunker::open_text(&address, "mainnet").unwrap();
        assert_eq!(asked["openText"], json!(text));
        assert_eq!(asked["transaction"], Value::Null);

        let other = bs58::encode(Keypair::new().sign_message(text.as_bytes()).as_ref()).into_string();
        assert!(create(&service, setup(&address, Some(other))).await.is_err());

        let signed = bs58::encode(owner.sign_message(text.as_bytes()).as_ref()).into_string();
        let built = create(&service, setup(&address, Some(signed))).await.unwrap();
        assert!(built["transaction"]["messageBytes"].is_string(), "{built}");
    }
}
