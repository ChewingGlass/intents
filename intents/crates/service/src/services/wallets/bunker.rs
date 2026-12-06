use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, BUNKER_PROGRAM};
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_planner::{Account, Budget, Transaction};
use sdp_intents_spec::Address;

use super::{Execution, Relay};
use crate::requests::wallets::{CreateWallet, WalletPayers};
use crate::{Service, ServiceError};

pub(super) struct Identity {
    pub owner: Address,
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

pub(super) async fn identity(service: &Service, vault: &str) -> Result<Identity, ServiceError> {
    let vault =
        from_base58(vault).ok_or_else(|| ServiceError::invalid_request("wallet.address is not a base58 address"))?;
    let lookup_address = bunker::wallet_lookup_address(&vault).map_err(refused)?;
    let known_owner = service.bunker_owners.get(&vault);
    let known_bunker = known_owner.map(|owner| bunker::addresses(&owner).map(|addresses| addresses.bunker));
    let known_bunker = known_bunker.transpose().map_err(refused)?;
    let reads: Vec<Address> = std::iter::once(lookup_address).chain(known_bunker).collect();
    let found = service.chain.accounts(&reads, Freshness::Live).await?;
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
        _ => service.chain.accounts(&[addresses.bunker], Freshness::Live).await?.into_iter().next().flatten(),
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

    Ok(Identity { owner, nonces, maximum, state: control.data.clone() })
}

pub(crate) async fn create(service: &Service, body: CreateWallet) -> Result<Value, ServiceError> {
    let CreateWallet::Bunker { owner, execution, payers } = body;
    let payer = setup_payer(service, execution, payers.as_ref())?;

    let owner = from_base58(&owner).ok_or_else(|| ServiceError::invalid_request("owner is not a base58 address"))?;
    let addresses = bunker::addresses(&owner).map_err(refused)?;
    let lookup_address = bunker::wallet_lookup_address(&addresses.vault).map_err(refused)?;
    let found = service.chain.accounts(&[lookup_address, addresses.bunker], Freshness::Live).await?;
    let state = registration(&owner, &found)?;
    if state == Registration::Ready {
        return Ok(
            json!({ "wallet": { "address": base58(&addresses.vault), "type": "bunker" }, "signature": null, "transaction": null }),
        );
    }

    let opened = state == Registration::LookupMissing;
    let setup = setup_transaction(service, payer, &owner, opened).await?;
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
            signature: Some(crate::kora::register_wallet(service, &setup.message, &owner, opened).await?),
            transaction: None,
        },
    };

    if let Some(signature) = &result.signature {
        let registered = service
            .chain
            .accounts_after_write(&[lookup_address, addresses.bunker])
            .await
            .map_err(|error| ServiceError::confirmed_read(signature, error))?;
        if registration(&owner, &registered)? != Registration::Ready {
            return Err(refused("the confirmed registration has no wallet accounts"));
        }
    }

    Ok(
        json!({ "wallet": { "address": base58(&addresses.vault), "type": "bunker" }, "signature": result.signature, "transaction": result.transaction }),
    )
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
    opened: bool,
) -> Result<WalletSetup, ServiceError> {
    let transaction = Transaction {
        fee_payer: payer,
        priority_fee_lamports: 0,
        budget: Budget {
            compute_unit_limit: 200_000,
            heap_size: 32 * 1024,
            loaded_accounts_data_size_limit: 1_000_000,
        },
        instructions: bunker::wallet_registration(&payer, owner, opened).map_err(refused)?,
    };
    let recent = service.chain.latest_blockhash().await?;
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
