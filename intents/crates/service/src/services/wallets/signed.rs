//! What a settings change and a cancel share: the owner's signature of the call's text, and the
//! transaction that runs the call.

use sdp_intents_client::bunker::{self, BunkerCall};
use sdp_intents_client::json::base64;
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

use super::Execution;
use crate::requests::wallets::WalletPayers;
use crate::{Service, ServiceError};

/// The owner's base58 signature of the call's text. `action` names what the text authorizes.
pub(super) fn owner_signature(
    call: &BunkerCall,
    owner: &Address,
    signature: &str,
    action: &str,
) -> Result<[u8; 64], ServiceError> {
    let signature = bs58::decode(signature)
        .into_vec()
        .ok()
        .and_then(|bytes| <[u8; 64]>::try_from(bytes).ok())
        .ok_or_else(|| invalid("signature must be a base58 Ed25519 signature"))?;

    if !solana_signature::Signature::from(signature).verify(&owner.0, call.text.as_bytes()) {
        return Err(invalid(format!("the signature does not authorize this {action}")));
    }

    Ok(signature)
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
        signature: &[u8; 64],
        payer: &Address,
    ) -> Result<Self, ServiceError> {
        let transaction = bunker::signed_transaction(call, signature, payer).map_err(invalid)?;
        let recent = service.chain.latest_blockhash().await?;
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
