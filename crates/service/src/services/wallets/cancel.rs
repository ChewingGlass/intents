//! The owner's cancel of the texts that have not run: every text, or one lane's. With relay
//! execution, Kora sponsors the cancel. Otherwise `payers.fee` signs and sends it.

use sdp_intents_client::bunker::{self, CancelScope};
use serde_json::{json, Value};

use super::bunker::{identity, Identity};
use super::signed::{invalid, owner_signature, payer, SignedCall};
use super::Execution;
use crate::owner_signature::SignedText;
use crate::requests::wallets::{CancelAuthorization, CancelRequest};
use crate::{Service, ServiceError};

pub(crate) async fn handle(service: &Service, vault: &str, body: CancelRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let (authorization, signature) = match body {
        CancelRequest::Prepare { lane, execution, payers } => {
            let nonce = scope(&identity, lane)?.nonce_text();
            (CancelAuthorization { lane, nonce, execution, payers }, None)
        }
        CancelRequest::Submit { authorization, signature, signed_form } => {
            (authorization, Some(SignedText::read(&signature, signed_form.as_ref())?))
        }
    };

    let scope = scope(&identity, authorization.lane)?;
    if authorization.nonce != scope.nonce_text() {
        return Err(invalid("the nonce moved; prepare the cancel again"));
    }

    let kind = identity.owner_key.kind();
    let call =
        bunker::cancel_call(&identity.owner, kind, &identity.addresses, &service.cluster, &scope).map_err(invalid)?;
    let payer = payer(service, authorization.execution, authorization.payers.as_ref())?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    let signature = owner_signature(&call, &identity.owner_key, &signature, "cancel")?;
    let signed = SignedCall::compile(service, &call, &signature, &payer, authorization.execution).await?;
    match authorization.execution {
        Execution::Relay { .. } => {
            let written = vec![identity.addresses.bunker()];
            let signature =
                crate::kora::submit_owner_call(service, &signed.message, &call, &signature, written).await?;

            Ok(json!({ "kind": "done", "signature": signature, "transaction": null }))
        }
        Execution::Wallet => Ok(signed.for_wallet()),
    }
}

fn scope(identity: &Identity, lane: Option<u8>) -> Result<CancelScope, ServiceError> {
    CancelScope::of(&identity.nonces, lane).map_err(|_| invalid("lane is 0 to 7"))
}
