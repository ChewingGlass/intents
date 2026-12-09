use sdp_intents_client::bunker::{self, MessageAge, MessageWindow, Settings};
use serde_json::{json, Value};

use super::signed::{invalid, owner_signature, payer, SignedCall};
use super::{bunker::identity, Execution};
use crate::owner_signature::{OwnerKey, SignedText};
use crate::requests::wallets::{SettingsAuthorization, SettingsRequest};
use crate::{Service, ServiceError};

pub(crate) async fn handle(service: &Service, vault: &str, body: SettingsRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let now = crate::bunker::now(service).await?;
    let (authorization, signature) = match body {
        SettingsRequest::Prepare { max_message_age_seconds, execution, payers } => {
            // The text starts early, as an intent's does, and lives `duration` from its start.
            let duration = u64::from(identity.maximum.seconds().min(MessageAge::DEFAULT.seconds()));
            let issued_at = now.saturating_sub(bunker::CLOCK_SKEW_SECONDS.min(duration / 2));
            let expires_at = issued_at.checked_add(duration).ok_or_else(|| invalid("invalid expiry"))?;

            (
                SettingsAuthorization {
                    max_message_age_seconds,
                    issued_at,
                    expires_at,
                    nonce: identity.nonces.epoch_nonce().text(),
                    execution,
                    payers,
                },
                None,
            )
        }
        SettingsRequest::Submit { authorization, signature, signed_form } => {
            (authorization, Some(SignedText::read(&signature, signed_form.as_ref())?))
        }
    };

    if authorization.nonce != identity.nonces.epoch_nonce().text() {
        return Err(invalid("the wallet nonce changed; prepare the settings change again"));
    }

    let window = MessageWindow::new(authorization.issued_at, authorization.expires_at, now, identity.maximum)
        .map_err(|_| invalid("the settings authorization is outside the wallet's message lifetime"))?;
    let maximum = MessageAge::try_from(authorization.max_message_age_seconds)
        .map_err(|_| invalid("maxMessageAgeSeconds must be positive"))?;
    let settings = Settings {
        owner: &identity.owner,
        owner_kind: identity.owner_key.kind(),
        nonce: identity.nonces.epoch_nonce(),
        cluster: &service.cluster,
        window,
        maximum,
    };
    let call = bunker::settings_call(&settings).map_err(invalid)?;
    let payer = payer(service, authorization.execution, authorization.payers.as_ref())?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    submit(service, &identity.owner_key, &call, authorization.execution, payer, &signature).await
}

async fn submit(
    service: &Service,
    owner: &OwnerKey,
    call: &bunker::BunkerCall,
    execution: Execution,
    payer: sdp_intents_spec::Address,
    signature: &SignedText,
) -> Result<Value, ServiceError> {
    let signature = owner_signature(call, owner, signature, "settings change")?;
    let signed = SignedCall::compile(service, call, &signature, &payer, execution).await?;
    match execution {
        Execution::Relay { .. } => {
            let addresses = bunker::addresses(owner.address()).map_err(invalid)?;
            let written = vec![addresses.bunker, bunker::wallet_lookup_address(&addresses.vault).map_err(invalid)?];
            let signature = crate::kora::submit_owner_call(service, &signed.message, call, &signature, written).await?;

            Ok(json!({ "kind": "done", "signature": signature, "transaction": null }))
        }
        Execution::Wallet => Ok(signed.for_wallet()),
    }
}
