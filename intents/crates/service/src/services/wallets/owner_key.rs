//! The key account of an owner whose kind stores its key. Kora registers it before the open, which
//! verifies the owner's signature through it. A key account does not close, so its rent stays.

use core::cmp::Ordering;

use axum::http::StatusCode;
use base64::Engine as _;
use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, MlDsa44, OwnerKeyHeaderV1, OwnerKind, OwnerScheme as _, StoredKeyScheme as _};
use sdp_intents_client::json::{base58, from_base58};
use sdp_intents_planner::Account;
use sdp_intents_spec::Address;

use crate::owner_signature::OwnerKey;
use crate::requests::wallets::RegisterOwnerKey;
use crate::{Service, ServiceError};

/// A public key whose length and hash the request's kind and owner name.
struct StoredKey {
    owner: Address,
    public_key: Vec<u8>,
}

impl StoredKey {
    fn parse(body: &RegisterOwnerKey) -> Result<Self, ServiceError> {
        let kind = OwnerKind::try_from(body.owner_kind).map_err(|_| ServiceError::invalid_request("ownerKind is 1"))?;
        if kind != OwnerKind::MlDsa44 {
            return Err(ServiceError::invalid_request("only an ML-DSA-44 owner, ownerKind 1, stores its key"));
        }

        let owner =
            from_base58(&body.owner).ok_or_else(|| ServiceError::invalid_request("owner is not a base58 address"))?;
        let public_key = base64::engine::general_purpose::STANDARD
            .decode(&body.public_key)
            .map_err(|_| ServiceError::invalid_request("publicKey is not base64"))?;
        if public_key.len() != MlDsa44::PUBLIC_KEY_LEN {
            return Err(ServiceError::invalid_request(format!(
                "an ML-DSA-44 publicKey is {} bytes",
                MlDsa44::PUBLIC_KEY_LEN
            )));
        }

        if bunker::stored_key_owner(&public_key) != owner.0 {
            return Err(ServiceError::invalid_request("owner is not the SHA-256 of publicKey"));
        }

        Ok(Self { owner, public_key })
    }
}

type Layout = bunker::OwnerKeyLayout<MlDsa44>;

const SYSTEM_PROGRAM: Address = Address([0; 32]);

/// How far the key account is registered, as the bunker's `register_key` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyProgress {
    Absent,
    /// The account holds the key and is not complete. The canonical registration continues it.
    Partial,
    Full,
}

impl KeyProgress {
    /// Fails for an account that `register_key` refuses, and for an account with another key.
    fn read(account: Option<&Account>, public_key: &[u8]) -> Result<Self, ServiceError> {
        let Some(account) = account.filter(|account| account.owner != SYSTEM_PROGRAM) else {
            return Ok(Self::Absent);
        };

        if account.owner != bunker::BUNKER_PROGRAM {
            return Err(refused("the owner's key account belongs to another program"));
        }

        let kind = OwnerKeyHeaderV1::parse(&account.data).map(|header| header.kind());
        if kind != Ok(MlDsa44::KIND) || account.data.len() < Layout::PREPARED_OFFSET {
            return Err(refused("the owner's key account is not an ML-DSA-44 key account"));
        }

        if account.data.get(Layout::PUBLIC_KEY_OFFSET..Layout::PREPARED_OFFSET) != Some(public_key) {
            return Err(ServiceError::new(
                StatusCode::CONFLICT,
                "ownerKeyDiffers",
                "the owner's key account holds another key",
            ));
        }

        match account.data.len().cmp(&Layout::LEN) {
            Ordering::Less => Ok(Self::Partial),
            Ordering::Equal => Ok(Self::Full),
            Ordering::Greater => Err(refused("the owner's key account is longer than an ML-DSA-44 key account")),
        }
    }
}

/// Registers the key through Kora, from the progress that the key account shows. A complete
/// account needs no transaction, so its answer has a `null` signature. A partial one continues,
/// because each `register_key` call continues from the account it finds.
pub(crate) async fn register(service: &Service, body: RegisterOwnerKey) -> Result<Value, ServiceError> {
    let key = StoredKey::parse(&body)?;
    let key_account = bunker::owner_key_address::<MlDsa44>(&key.owner).map_err(refused)?;
    let found = service.chain.accounts(&[key_account], Freshness::Uncached).await?;
    let signature = match KeyProgress::read(found.first().and_then(Option::as_ref), &key.public_key)? {
        KeyProgress::Full => None,
        KeyProgress::Absent | KeyProgress::Partial => Some(registered(service, &key, &key_account).await?),
    };

    Ok(json!({ "owner": base58(&key.owner), "keyAccount": base58(&key_account), "signature": signature }))
}

/// Sends the canonical registration, and fails unless the key account is then complete.
async fn registered(service: &Service, key: &StoredKey, key_account: &Address) -> Result<String, ServiceError> {
    let signature = crate::kora::register_owner_key(service, &key.owner, &key.public_key).await?;
    let registered = service
        .chain
        .accounts(&[*key_account], Freshness::Uncached)
        .await
        .map_err(|error| ServiceError::confirmed_read(&signature, error))?;
    OwnerKey::read(OwnerKind::MlDsa44, key.owner, registered.first().and_then(Option::as_ref)).map_err(refused)?;

    Ok(signature)
}

fn refused(error: impl core::fmt::Display) -> ServiceError {
    ServiceError::refused("ownerKey", error.to_string())
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use solana_rpc_client_api::request::RpcRequest;

    use super::*;

    const KEY: [u8; 1_312] = [9; 1_312];

    fn request(owner: &Address, public_key: &[u8]) -> RegisterOwnerKey {
        RegisterOwnerKey {
            owner_kind: 1,
            owner: base58(owner),
            public_key: base64::engine::general_purpose::STANDARD.encode(public_key),
        }
    }

    fn owner() -> Address {
        Address(bunker::stored_key_owner(&KEY))
    }

    async fn refusal(service: &Service, body: RegisterOwnerKey) -> ServiceError {
        match register(service, body).await {
            Ok(answer) => panic!("registered: {answer}"),
            Err(error) => error,
        }
    }

    #[tokio::test]
    async fn a_key_of_another_length_is_refused_before_any_read() {
        let service = crate::tests::service_with(Default::default());

        let error = refusal(&service, request(&owner(), &KEY[1..])).await;

        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert!(error.message.contains("1312 bytes"), "{}", error.message);
        assert_eq!(service.chain.calls().get_multiple_accounts, 0);
    }

    #[tokio::test]
    async fn an_owner_that_is_not_the_hash_of_the_key_is_refused() {
        let service = crate::tests::service_with(Default::default());

        let error = refusal(&service, request(&Address([3; 32]), &KEY)).await;

        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert!(error.message.contains("SHA-256"), "{}", error.message);
        let ed25519 = RegisterOwnerKey { owner_kind: 0, ..request(&owner(), &KEY) };
        assert_eq!(refusal(&service, ed25519).await.status, StatusCode::BAD_REQUEST);
    }

    /// A service whose RPC answers a key account of `program` that holds `data`.
    fn with_key_account(program: &Address, data: &[u8]) -> std::sync::Arc<Service> {
        let account = json!({ "lamports": 1, "owner": base58(program), "executable": false, "rentEpoch": 0,
            "data": [base64::engine::general_purpose::STANDARD.encode(data), "base64"] });
        let answer = json!({ "context": { "slot": 5 }, "value": [account] });

        crate::tests::service_with([(RpcRequest::GetMultipleAccounts, answer)].into_iter().collect())
    }

    /// The first `len` bytes of a key account that holds `key`.
    fn key_account(key: &[u8], len: usize) -> Vec<u8> {
        let header = OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes();
        let mut data = [&header[..], key, &[0; 20_544]].concat();
        data.truncate(len);

        data
    }

    /// A complete account needs no transaction, so the service answers without Kora, which this
    /// service does not run.
    #[tokio::test]
    async fn a_complete_key_account_is_registered_with_no_transaction() {
        let service = with_key_account(&bunker::BUNKER_PROGRAM, &key_account(&KEY, Layout::LEN));

        let answer = register(&service, request(&owner(), &KEY)).await.unwrap();

        assert_eq!(answer["signature"], Value::Null);
        assert_eq!(answer["owner"], base58(&owner()));
    }

    /// Another sender began the registration, so the service continues it through Kora.
    #[tokio::test]
    async fn a_partial_key_account_with_the_key_continues() {
        let service = with_key_account(&bunker::BUNKER_PROGRAM, &key_account(&KEY, 10_240));

        let error = refusal(&service, request(&owner(), &KEY)).await;

        assert_eq!((error.status, error.code), (StatusCode::NOT_FOUND, "relayDisabled"));
    }

    #[tokio::test]
    async fn a_key_account_with_another_key_is_refused() {
        let service = with_key_account(&bunker::BUNKER_PROGRAM, &key_account(&[8; 1_312], Layout::LEN));

        let error = refusal(&service, request(&owner(), &KEY)).await;

        assert_eq!((error.status, error.code), (StatusCode::CONFLICT, "ownerKeyDiffers"));
    }

    #[tokio::test]
    async fn a_key_account_that_register_key_refuses_is_refused() {
        let other_program = with_key_account(&Address([4; 32]), &key_account(&KEY, Layout::LEN));
        let short = with_key_account(&bunker::BUNKER_PROGRAM, &key_account(&KEY, 100));

        for service in [other_program, short] {
            let error = refusal(&service, request(&owner(), &KEY)).await;

            assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", error.message);
        }
    }

    #[tokio::test]
    async fn a_new_key_needs_the_relay() {
        let answer = json!({ "context": { "slot": 5 }, "value": [null] });
        let service = crate::tests::service_with([(RpcRequest::GetMultipleAccounts, answer)].into_iter().collect());

        let error = refusal(&service, request(&owner(), &KEY)).await;

        assert_eq!((error.status, error.code), (StatusCode::NOT_FOUND, "relayDisabled"));
    }
}
