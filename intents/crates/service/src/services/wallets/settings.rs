use sdp_intents_client::bunker::{self, MessageAge, MessageWindow, Settings};
use serde_json::{json, Value};

use super::signed::{invalid, owner_signature, SignedCall};
use super::{bunker::identity, Execution};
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
        SettingsRequest::Submit { authorization, signature } => (authorization, Some(signature)),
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
        nonce: identity.nonces.epoch_nonce(),
        cluster: &service.cluster,
        window,
        maximum,
    };
    let call = bunker::settings_call(&settings).map_err(invalid)?;
    let payer = payer(service, &authorization)?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    submit(service, &settings, &call, authorization.execution, payer, &signature).await
}

async fn submit(
    service: &Service,
    settings: &Settings<'_>,
    call: &bunker::BunkerCall,
    execution: Execution,
    payer: sdp_intents_spec::Address,
    signature: &str,
) -> Result<Value, ServiceError> {
    let signature = owner_signature(call, settings.owner, signature, "settings change")?;
    let signed = SignedCall::compile(service, call, &signature, &payer).await?;
    match execution {
        Execution::Relay { .. } => {
            let signature = crate::kora::configure_wallet(service, &signed.message, settings, &signature).await?;

            Ok(json!({ "kind": "done", "signature": signature, "transaction": null }))
        }
        Execution::Wallet => Ok(signed.for_wallet()),
    }
}

fn payer(service: &Service, authorization: &SettingsAuthorization) -> Result<sdp_intents_spec::Address, ServiceError> {
    let explicit = authorization
        .payers
        .as_ref()
        .map(|payers| {
            sdp_intents_client::json::from_base58(&payers.fee)
                .ok_or_else(|| invalid("payers.fee is not a base58 address"))
        })
        .transpose()?;

    match authorization.execution {
        Execution::Wallet => explicit.ok_or_else(|| invalid("settings require payers.fee or relay execution")),
        Execution::Relay { .. } => {
            let payer = service.bunker_relay.as_ref().ok_or_else(|| invalid("local-kora is unavailable"))?.payer();
            if explicit.is_some_and(|explicit| explicit != payer) {
                return Err(invalid("payers.fee conflicts with the selected relay"));
            }

            Ok(payer)
        }
    }
}
