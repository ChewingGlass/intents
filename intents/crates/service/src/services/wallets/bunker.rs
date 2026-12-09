use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, BunkerAddresses, OwnerKind, BUNKER_PROGRAM};
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_planner::Account;
use sdp_intents_spec::Address;

use super::{Execution, Relay};
use crate::kora::CoSignature;
use crate::owner_signature::{OwnerKey, SignedText};
use crate::requests::wallets::{CreateWallet, WalletPayers};
use crate::{Service, ServiceError};

pub(super) struct Identity {
    pub owner: Address,
    pub addresses: BunkerAddresses,
    pub owner_key: OwnerKey,
    pub nonces: bunker::BunkerNonces,
    pub maximum: bunker::MessageAge,
    /// The bunker account's data, which holds its scope.
    pub state: Vec<u8>,
}

/// The bunker and the index of each vault that the service has seen. A vault's lookup never
/// changes, so a later request reads only the bunker. The owner can change, so it is not kept.
#[derive(Default)]
pub struct BunkerVaults {
    by_vault: Mutex<HashMap<Address, BunkerAddresses>>,
}

/// Past this many vaults, the service forgets them all and learns each again.
const MAX_KEPT_VAULTS: usize = 10_000;

impl BunkerVaults {
    fn get(&self, vault: &Address) -> Option<BunkerAddresses> {
        self.by_vault.lock().ok()?.get(vault).copied()
    }

    fn keep(&self, addresses: BunkerAddresses) {
        let Ok(mut by_vault) = self.by_vault.lock() else { return };

        if by_vault.len() >= MAX_KEPT_VAULTS {
            by_vault.clear();
        }

        by_vault.insert(addresses.vault(), addresses);
    }
}

/// A transaction that the service did not send can move a lane or change the owner within the
/// cache's `max_age`. The owner signs the lane's nonce, so the read of the bunker's account is
/// uncached.
pub(super) async fn identity(service: &Service, vault: &str) -> Result<Identity, ServiceError> {
    let vault =
        from_base58(vault).ok_or_else(|| ServiceError::invalid_request("wallet.address is not a base58 address"))?;
    let addresses = vault_of(service, &vault).await?;
    let bunker_state =
        service.chain.accounts(&[addresses.bunker()], Freshness::Uncached).await?.into_iter().next().flatten();
    let control = bunker_state
        .as_ref()
        .filter(|account| account.owner == BUNKER_PROGRAM)
        .ok_or_else(|| refused("the wallet has no bunker state"))?;
    let owner = bunker::bunker_owner(&control.data).ok_or_else(|| refused("the bunker state is invalid"))?;

    let nonces = bunker::nonces(&control.data).ok_or_else(|| refused("the bunker's nonces are invalid"))?;

    let maximum =
        bunker::bunker_maximum(&control.data).ok_or_else(|| refused("the bunker's message lifetime is invalid"))?;

    let kind =
        bunker::bunker_owner_kind(&control.data).ok_or_else(|| refused("the bunker names an unknown owner kind"))?;
    let owner_key = owner_key(service, owner, kind).await?;

    Ok(Identity { owner, addresses, owner_key, nonces, maximum, state: control.data.clone() })
}

/// The bunker and the index of `vault`, from its wallet lookup. The bunker program writes the lookup
/// at the vault's seeds, so the lookup's bunker and index derive `vault`.
async fn vault_of(service: &Service, vault: &Address) -> Result<BunkerAddresses, ServiceError> {
    if let Some(known) = service.bunker_vaults.get(vault) {
        return Ok(known);
    }

    let lookup_address = bunker::wallet_lookup_address(vault).map_err(refused)?;
    let found = service.chain.accounts(&[lookup_address], Freshness::Uncached).await?;
    let lookup = found
        .first()
        .and_then(Option::as_ref)
        .filter(|account| account.owner == BUNKER_PROGRAM)
        .ok_or_else(|| refused("the vault has no registered bunker wallet lookup"))?;
    let addresses = bunker::wallet_lookup_vault(&lookup.data)
        .ok_or_else(|| refused("the wallet lookup is invalid"))?
        .map_err(refused)?;

    if addresses.vault() != *vault {
        return Err(refused("the wallet lookup belongs to another vault"));
    }

    service.bunker_vaults.keep(addresses);

    Ok(addresses)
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

/// Opens the bunker of `createKey`, which also registers its default vault. A bunker that is not
/// open answers its open text first. With relay execution, an open answers its message for the
/// create key to sign, and the request with that signature sends it.
pub(crate) async fn create(service: &Service, body: CreateWallet) -> Result<Value, ServiceError> {
    let request = SetupRequest::parse(body)?;
    let payer = setup_payer(service, request.execution, request.payers.as_ref())?;
    let addresses = BunkerAddresses::opened_by(&request.create_key).map_err(refused)?;
    let wallet = json!({ "address": base58(&addresses.vault()), "type": "bunker" });
    let reads = [bunker::wallet_lookup_address(&addresses.vault()).map_err(refused)?, addresses.bunker()];
    let state =
        registration_state(&request.owner, &addresses, &service.chain.accounts(&reads, Freshness::Live).await?)?;
    if state == Registration::Ready {
        return Ok(json!({ "wallet": wallet, "signature": null, "transaction": null, "openText": null }));
    }

    let open_text = bunker::open_text(&request.create_key, &service.cluster).map_err(refused)?;
    let Some(signed) = &request.signed else {
        return Ok(json!({ "wallet": wallet, "signature": null, "transaction": null, "openText": open_text }));
    };

    let key = owner_key(service, request.owner, request.owner_kind).await?;
    let signature = signed
        .verified(&key, &open_text, "the signature is not the owner's signature of the open text")
        .map_err(refused)?;
    let signed = bunker::SignedOpen { kind: request.owner_kind, signature };
    let open = bunker::BunkerOpen { create_key: request.create_key, owner: request.owner, signed };
    let setup = Setup { service, payer, open: &open, execution: request.execution };
    let result = match (request.execution, &request.co_signed) {
        (Execution::Wallet, _) | (Execution::Relay { .. }, None) => setup.for_signers().await?,
        (Execution::Relay { .. }, Some(co_signed)) => setup.relayed(&request.owner, co_signed).await?,
    };

    if let Some(signature) = &result.signature {
        let registered = service
            .chain
            .accounts(&reads, Freshness::Uncached)
            .await
            .map_err(|error| ServiceError::confirmed_read(signature, error))?;
        if registration_state(&request.owner, &addresses, &registered)? != Registration::Ready {
            return Err(refused("the confirmed open has no wallet accounts"));
        }
    }

    Ok(json!({ "wallet": wallet, "signature": result.signature, "transaction": result.transaction, "openText": null }))
}

/// A wallet setup request, with its addresses parsed. `co_signed` is the relayed message of an open
/// with the create key's signature.
struct SetupRequest {
    create_key: Address,
    owner: Address,
    owner_kind: OwnerKind,
    execution: Execution,
    payers: Option<WalletPayers>,
    signed: Option<SignedText>,
    co_signed: Option<CoSigned>,
}

struct CoSigned {
    message: WireMessage,
    create_key: CoSignature,
}

impl SetupRequest {
    fn parse(body: CreateWallet) -> Result<Self, ServiceError> {
        let CreateWallet::Bunker {
            create_key,
            owner,
            owner_kind,
            execution,
            payers,
            signature,
            signed_form,
            message_bytes,
            create_key_signature,
        } = body;
        let address = |text: &str, name: &str| {
            from_base58(text).ok_or_else(|| ServiceError::invalid_request(format!("{name} is not a base58 address")))
        };
        let create_key = address(&create_key, "createKey")?;
        let co_signed = match (message_bytes, create_key_signature) {
            (None, None) => None,
            (Some(message), Some(signature)) => Some(CoSigned {
                message: WireMessage::parse(&crate::kora::from_base64(&message).map_err(refused)?)?,
                create_key: crate::kora::co_signature(&base58(&create_key), &signature)?,
            }),
            _ => return Err(ServiceError::invalid_request("messageBytes comes with createKeySignature")),
        };

        Ok(Self {
            create_key,
            owner: address(&owner, "owner")?,
            owner_kind: OwnerKind::try_from(owner_kind)
                .map_err(|_| ServiceError::invalid_request("ownerKind is 0 or 1"))?,
            execution,
            payers,
            signed: signature.map(|signature| SignedText::read(&signature, signed_form.as_ref())).transpose()?,
            co_signed,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Registration {
    Ready,
    BunkerMissing,
}

/// The state of the default vault's registration from its lookup and its bunker. An open bunker
/// must name `owner`, and its lookup must name the bunker and the index.
fn registration_state(
    owner: &Address,
    addresses: &BunkerAddresses,
    found: &[Option<Account>],
) -> Result<Registration, ServiceError> {
    let [lookup, control] = found else { return Err(refused("the RPC returned another account count")) };
    if control
        .as_ref()
        .is_some_and(|control| control.owner != BUNKER_PROGRAM || bunker::bunker_owner(&control.data) != Some(*owner))
    {
        return Err(refused("the existing bunker state is invalid or names another owner"));
    }

    match (lookup, control) {
        (Some(lookup), Some(_)) => {
            let named = bunker::wallet_lookup_vault(&lookup.data).and_then(Result::ok);
            if lookup.owner != BUNKER_PROGRAM || named != Some(*addresses) {
                return Err(refused("the existing wallet lookup is invalid"));
            }

            Ok(Registration::Ready)
        }
        (Some(_), None) => Err(refused("the wallet lookup has no bunker state")),
        (None, Some(_)) => Err(refused("the bunker has no wallet lookup of its default vault")),
        (None, None) => Ok(Registration::BunkerMissing),
    }
}

struct SetupResult {
    signature: Option<String>,
    transaction: Option<Value>,
}

struct SetupMessage {
    message: WireMessage,
    last_valid_block_height: u64,
}

/// The open transaction of one request.
struct Setup<'a> {
    service: &'a Service,
    payer: Address,
    open: &'a bunker::BunkerOpen<'a>,
    execution: Execution,
}

impl Setup<'_> {
    async fn message(&self) -> Result<SetupMessage, ServiceError> {
        let transaction = bunker::open_transaction(self.payer, self.open).map_err(refused)?;
        let recent = self.execution.recent_blockhash(&self.service.chain).await?;
        let message = WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(refused)?;

        Ok(SetupMessage { message, last_valid_block_height: recent.last_valid_block_height })
    }

    /// The message for its signers: the payer and the create key.
    async fn for_signers(&self) -> Result<SetupResult, ServiceError> {
        let setup = self.message().await?;

        Ok(SetupResult {
            signature: None,
            transaction: Some(json!({
                "version": setup.message.version().json(),
                "messageBytes": base64(setup.message.bytes()),
                "lastValidBlockHeight": setup.last_valid_block_height.to_string(),
                "presigned": [],
            })),
        })
    }

    /// Kora signs and sends the open that the create key signed.
    async fn relayed(&self, owner: &Address, co_signed: &CoSigned) -> Result<SetupResult, ServiceError> {
        let signed = [co_signed.create_key];
        let signature = crate::kora::open_bunker(self.service, &co_signed.message, owner, self.open, &signed).await?;

        Ok(SetupResult { signature: Some(signature), transaction: None })
    }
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
    const CREATE_KEY: Address = Address([4; 32]);

    fn opened() -> BunkerAddresses {
        BunkerAddresses::opened_by(&CREATE_KEY).unwrap()
    }

    fn lookup() -> Vec<u8> {
        let bunker = opened().bunker();

        [account_discriminator("WalletLookupV1").as_slice(), &[1], &bunker.0, &[0, 255], &[0; 5]].concat()
    }

    fn bunker_account(owner: &Address, lane_zero: [u8; 32]) -> Vec<u8> {
        let mut header = bunker::BunkerHeaderV1::new(owner, OwnerKind::Ed25519, &CREATE_KEY);
        header.lanes[0] = lane_zero;

        header.account_data(&[]).unwrap()
    }

    fn answer(accounts: &[Vec<u8>]) -> Value {
        let account = |data: &Vec<u8>| {
            let data = base64::engine::general_purpose::STANDARD.encode(data);

            json!({ "lamports": 1, "data": [data, "base64"], "owner": base58(&BUNKER_PROGRAM), "executable": false, "rentEpoch": 0 })
        };

        json!({ "context": { "slot": 5 }, "value": accounts.iter().map(account).collect::<Vec<_>>() })
    }

    /// The payer's wallet sends a text, which moves lane 0, between two plans. The cache holds the
    /// bunker's account for a minute, and the second plan still reads the new nonce. The second
    /// plan reads only the bunker, because the service keeps the vault's lookup.
    #[tokio::test]
    async fn a_plan_reads_the_nonce_that_another_send_moved() {
        let (before, after) = ([0; 32], [7; 32]);
        let mocks = [
            (RpcRequest::GetMultipleAccounts, answer(&[lookup()])),
            (RpcRequest::GetMultipleAccounts, answer(&[bunker_account(&OWNER, before)])),
            (RpcRequest::GetMultipleAccounts, answer(&[bunker_account(&OWNER, after)])),
        ];
        let service = crate::tests::service_with_max_age(mocks.into_iter().collect(), Duration::from_secs(60));
        let vault = base58(&opened().vault());

        let first = identity(&service, &vault).await.unwrap();
        let second = identity(&service, &vault).await.unwrap();

        assert_eq!(first.nonces.lanes[0], before);
        assert_eq!(second.nonces.lanes[0], after);
        assert_eq!(first.addresses, opened());
        assert_eq!(service.chain.calls().get_multiple_accounts, 3);
    }

    /// The owner changes between two plans. The service keeps the vault's bunker, and still reads
    /// the owner from the bunker on each request.
    #[tokio::test]
    async fn the_owner_comes_from_the_bunker_on_each_request() {
        let new_owner = Address([8; 32]);
        let mocks = [
            (RpcRequest::GetMultipleAccounts, answer(&[lookup()])),
            (RpcRequest::GetMultipleAccounts, answer(&[bunker_account(&OWNER, [0; 32])])),
            (RpcRequest::GetMultipleAccounts, answer(&[bunker_account(&new_owner, [0; 32])])),
        ];
        let service = crate::tests::service_with_max_age(mocks.into_iter().collect(), Duration::from_secs(60));
        let vault = base58(&opened().vault());

        assert_eq!(identity(&service, &vault).await.unwrap().owner, OWNER);
        assert_eq!(identity(&service, &vault).await.unwrap().owner, new_owner);
    }

    /// A vault with no wallet lookup is refused, and so is a lookup that names another vault.
    #[tokio::test]
    async fn a_vault_without_its_lookup_is_refused() {
        let other = [account_discriminator("WalletLookupV1").as_slice(), &[1], &[9; 32], &[0, 255], &[0; 5]].concat();
        let mocks = [
            (RpcRequest::GetMultipleAccounts, json!({ "context": { "slot": 5 }, "value": [null] })),
            (RpcRequest::GetMultipleAccounts, answer(&[other])),
        ];
        let service = crate::tests::service_with(mocks.into_iter().collect());
        let vault = base58(&opened().vault());

        let missing = identity(&service, &vault).await.err().map(|error| format!("{error:?}")).unwrap_or_default();
        assert!(missing.contains("no registered bunker wallet lookup"), "{missing}");
        let another = identity(&service, &vault).await.err().map(|error| format!("{error:?}")).unwrap_or_default();
        assert!(another.contains("belongs to another vault"), "{another}");
    }

    fn missing() -> Value {
        json!({ "context": { "slot": 5 }, "value": [null, null] })
    }

    fn setup(owner: &Address, signature: Option<String>) -> CreateWallet {
        CreateWallet::Bunker {
            create_key: base58(&CREATE_KEY),
            owner: base58(owner),
            owner_kind: 0,
            execution: Execution::Wallet,
            payers: Some(WalletPayers { fee: base58(&Address([9; 32])) }),
            signature,
            signed_form: None,
            message_bytes: None,
            create_key_signature: None,
        }
    }

    /// A bunker that is not open answers the open text of its create key first. Only the owner's
    /// signature of that text builds the open, which the create key signs.
    #[tokio::test]
    async fn an_open_needs_the_owners_signature_of_the_open_text() {
        use solana_keypair::Keypair;
        use solana_signer::Signer as _;

        let owner = Keypair::new();
        let address = Address(owner.pubkey().to_bytes());
        let mocks = [missing(), missing(), missing()].map(|answer| (RpcRequest::GetMultipleAccounts, answer));
        let service = crate::tests::service_with(mocks.into_iter().collect());

        let asked = create(&service, setup(&address, None)).await.unwrap();
        let text = bunker::open_text(&CREATE_KEY, "mainnet").unwrap();
        assert_eq!(asked["openText"], json!(text));
        assert_eq!(asked["wallet"]["address"], json!(base58(&opened().vault())));
        assert_eq!(asked["transaction"], Value::Null);

        let other = bs58::encode(Keypair::new().sign_message(text.as_bytes()).as_ref()).into_string();
        assert!(create(&service, setup(&address, Some(other))).await.is_err());

        let signed = bs58::encode(owner.sign_message(text.as_bytes()).as_ref()).into_string();
        let built = create(&service, setup(&address, Some(signed))).await.unwrap();
        let bytes =
            base64::engine::general_purpose::STANDARD.decode(built["transaction"]["messageBytes"].as_str().unwrap());
        let message = WireMessage::parse(&bytes.unwrap()).unwrap();
        assert_eq!(message.signers(), [Address([9; 32]), CREATE_KEY]);
    }

    /// An open bunker of another owner is refused before any transaction.
    #[tokio::test]
    async fn a_bunker_of_another_owner_is_refused() {
        let found = json!({ "context": { "slot": 5 }, "value": [null, answer(&[bunker_account(&Address([8; 32]), [0; 32])])["value"][0]] });
        let service = crate::tests::service_with([(RpcRequest::GetMultipleAccounts, found)].into_iter().collect());

        assert!(create(&service, setup(&OWNER, None)).await.is_err());
    }
}
