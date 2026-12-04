//! The owner's cancel of the texts that have not run: every text, or one lane's. The fee payer
//! sends the cancel, so it runs with wallet execution.

use sdp_intents_client::bunker::{self, CancelScope, Lane};
use sdp_intents_client::json::{base64, from_base58};
use sdp_intents_client::message::{MessageVersion, WireMessage};
use serde_json::{json, Value};

use super::bunker::{identity, Identity};
use crate::requests::wallets::{CancelAuthorization, CancelRequest};
use crate::{Service, ServiceError};

pub(crate) async fn handle(service: &Service, vault: &str, body: CancelRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let (authorization, signature) = match body {
        CancelRequest::Prepare { lane, payers } => {
            let nonce = scope(&identity, lane).map(|scope| nonce_text(&scope))?;
            (CancelAuthorization { lane, nonce, payers }, None)
        }
        CancelRequest::Submit { authorization, signature } => (authorization, Some(signature)),
    };

    let scope = scope(&identity, authorization.lane)?;
    if authorization.nonce != nonce_text(&scope) {
        return Err(invalid("the nonce moved; prepare the cancel again"));
    }

    let call = bunker::cancel_call(&identity.owner, &service.cluster, &scope).map_err(invalid)?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    let signature = bs58::decode(signature)
        .into_vec()
        .ok()
        .and_then(|bytes| <[u8; 64]>::try_from(bytes).ok())
        .ok_or_else(|| invalid("signature must be a base58 Ed25519 signature"))?;
    if !solana_signature::Signature::from(signature).verify(&identity.owner.0, call.text.as_bytes()) {
        return Err(invalid("the signature does not authorize this cancel"));
    }

    let payer = from_base58(&authorization.payers.fee).ok_or_else(|| invalid("payers.fee is not a base58 address"))?;
    let transaction = bunker::signed_transaction(&call, &signature, &payer).map_err(invalid)?;
    let recent = service.chain.latest_blockhash().await?;
    let message = WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(invalid)?;

    Ok(json!({ "kind": "done", "signature": null, "transaction": {
        "version": 1, "messageBytes": base64(message.bytes()), "presigned": [],
        "lastValidBlockHeight": recent.last_valid_block_height.to_string() } }))
}

fn scope(identity: &Identity, lane: Option<u8>) -> Result<CancelScope, ServiceError> {
    Ok(match lane {
        None => CancelScope::All(identity.nonces.epoch_nonce()),
        Some(lane) => {
            let lane = Lane::try_from(lane).map_err(|_| invalid("lane is 0 to 7"))?;
            CancelScope::Lane(identity.nonces.lane_nonce(lane))
        }
    })
}

fn nonce_text(scope: &CancelScope) -> String {
    match scope {
        CancelScope::All(nonce) => nonce.text(),
        CancelScope::Lane(nonce) => nonce.text(),
    }
}

fn invalid(error: impl core::fmt::Display) -> ServiceError {
    ServiceError::invalid_request(error.to_string())
}
