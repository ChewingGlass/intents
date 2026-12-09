//! What a settings change and a cancel share: the owner's signature of the call's text, and the
//! transaction that runs the call.

use sdp_intents_client::bunker::{self, BunkerCall, TextSignature};
use sdp_intents_client::json::base64;
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

use super::Execution;
use crate::owner_signature::{OwnerKey, SignedText};
use crate::requests::wallets::WalletPayers;
use crate::{Service, ServiceError};

/// The owner's signature of the call's text. `action` names what the text authorizes.
pub(super) fn owner_signature<'s>(
    call: &BunkerCall,
    owner: &Address,
    signed: &'s SignedText,
    action: &str,
) -> Result<TextSignature<'s>, ServiceError> {
    signed
        .verified(&OwnerKey::Ed25519(owner), &call.text, &format!("the signature does not authorize this {action}"))
        .map_err(invalid)
}

/// The call's transaction with the owner's signature, as a message that the payer signs and sends.
pub(super) struct SignedCall {
    pub(super) message: WireMessage,
    last_valid_block_height: u64,
}

impl SignedCall {
    pub(super) async fn compile(
        service: &Service,
        call: &BunkerCall,
        signature: &TextSignature<'_>,
        payer: &Address,
        execution: Execution,
    ) -> Result<Self, ServiceError> {
        let transaction = bunker::signed_transaction(call, signature, payer).map_err(invalid)?;
        let recent = execution.recent_blockhash(&service.chain).await?;
        let message = WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(invalid)?;

        Ok(Self { message, last_valid_block_height: recent.last_valid_block_height })
    }

    /// The answer when the caller's wallet signs and sends the transaction.
    pub(super) fn for_wallet(&self) -> Value {
        json!({ "kind": "done", "signature": null, "transaction": {
            "version": 1, "messageBytes": base64(self.message.bytes()), "presigned": [],
            "lastValidBlockHeight": self.last_valid_block_height.to_string() } })
    }
}

/// Who pays an owner's call: `payers.fee` with wallet execution, or the relay's fee payer.
pub(super) fn payer(
    service: &Service,
    execution: Execution,
    payers: Option<&WalletPayers>,
) -> Result<Address, ServiceError> {
    let explicit = payers
        .map(|payers| {
            sdp_intents_client::json::from_base58(&payers.fee)
                .ok_or_else(|| invalid("payers.fee is not a base58 address"))
        })
        .transpose()?;

    match execution {
        Execution::Wallet => explicit.ok_or_else(|| invalid("the call requires payers.fee or relay execution")),
        Execution::Relay { .. } => {
            let payer = service.bunker_relay.as_ref().ok_or_else(|| invalid("local-kora is unavailable"))?.payer();
            if explicit.is_some_and(|explicit| explicit != payer) {
                return Err(invalid("payers.fee conflicts with the selected relay"));
            }

            Ok(payer)
        }
    }
}

pub(super) fn invalid(error: impl core::fmt::Display) -> ServiceError {
    ServiceError::invalid_request(error.to_string())
}
