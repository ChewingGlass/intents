//! The owner's cancel of the texts that have not run: every text, or one lane's. The fee payer
//! sends the cancel, so it runs with wallet execution.

use sdp_intents_client::bunker::{self, CancelScope};
use sdp_intents_client::json::from_base58;
use serde_json::{json, Value};

use super::bunker::{identity, Identity};
use super::signed::{invalid, owner_signature, SignedCall};
use crate::requests::wallets::{CancelAuthorization, CancelRequest};
use crate::{Service, ServiceError};

pub(crate) async fn handle(service: &Service, vault: &str, body: CancelRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let (authorization, signature) = match body {
        CancelRequest::Prepare { lane, payers } => {
            let nonce = scope(&identity, lane)?.nonce_text();
            (CancelAuthorization { lane, nonce, payers }, None)
        }
        CancelRequest::Submit { authorization, signature } => (authorization, Some(signature)),
    };

    let scope = scope(&identity, authorization.lane)?;
    if authorization.nonce != scope.nonce_text() {
        return Err(invalid("the nonce moved; prepare the cancel again"));
    }

    let call = bunker::cancel_call(&identity.owner, &service.cluster, &scope).map_err(invalid)?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    let signature = owner_signature(&call, &identity.owner, &signature, "cancel")?;
    let payer = from_base58(&authorization.payers.fee).ok_or_else(|| invalid("payers.fee is not a base58 address"))?;

    Ok(SignedCall::compile(service, &call, &signature, &payer).await?.for_wallet())
}

fn scope(identity: &Identity, lane: Option<u8>) -> Result<CancelScope, ServiceError> {
    CancelScope::of(&identity.nonces, lane).map_err(|_| invalid("lane is 0 to 7"))
}
