//! The key account of an owner whose kind stores its key. Kora registers it before the open, which
//! verifies the owner's signature through it. A key account does not close, so its rent stays.

use base64::Engine as _;
use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, MlDsa44, OwnerKind, StoredKeyScheme as _};
use sdp_intents_client::json::{base58, from_base58};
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

/// Registers the key through Kora. An owner whose key account exists gets no second registration,
/// so a retry after a landed registration reads the account and goes on to the open.
pub(crate) async fn register(service: &Service, body: RegisterOwnerKey) -> Result<Value, ServiceError> {
    let key = StoredKey::parse(&body)?;
    let key_account = bunker::owner_key_address::<MlDsa44>(&key.owner).map_err(refused)?;
    let found = service.chain.accounts(&[key_account], Freshness::Uncached).await?;
    if found.first().is_some_and(Option::is_some) {
        return Err(ServiceError::new(
            axum::http::StatusCode::CONFLICT,
            "ownerKeyRegistered",
            "the owner's key account exists",
        ));
    }

    let signature = crate::kora::register_owner_key(service, &key.owner, &key.public_key).await?;
    let registered = service
        .chain
        .accounts(&[key_account], Freshness::Uncached)
        .await
        .map_err(|error| ServiceError::confirmed_read(&signature, error))?;
    OwnerKey::read(OwnerKind::MlDsa44, key.owner, registered.first().and_then(Option::as_ref)).map_err(refused)?;

    Ok(json!({ "owner": base58(&key.owner), "keyAccount": base58(&key_account), "signature": signature }))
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

    /// The account exists, so the service refuses before it asks for Kora, which this service
    /// does not run.
    #[tokio::test]
    async fn an_owner_whose_key_account_exists_gets_no_second_registration() {
        let account = json!({ "lamports": 1, "data": ["", "base64"], "owner": base58(&bunker::BUNKER_PROGRAM),
            "executable": false, "rentEpoch": 0 });
        let answer = json!({ "context": { "slot": 5 }, "value": [account] });
        let service = crate::tests::service_with([(RpcRequest::GetMultipleAccounts, answer)].into_iter().collect());

        let error = refusal(&service, request(&owner(), &KEY)).await;

        assert_eq!((error.status, error.code), (StatusCode::CONFLICT, "ownerKeyRegistered"));
    }

    #[tokio::test]
    async fn a_new_key_needs_the_relay() {
        let answer = json!({ "context": { "slot": 5 }, "value": [null] });
        let service = crate::tests::service_with([(RpcRequest::GetMultipleAccounts, answer)].into_iter().collect());

        let error = refusal(&service, request(&owner(), &KEY)).await;

        assert_eq!((error.status, error.code), (StatusCode::NOT_FOUND, "relayDisabled"));
    }
}
