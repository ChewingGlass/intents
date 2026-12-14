//! A submitted Vector transaction as a page reads it before a key that the page generated signs it.
//! The answer holds the commitment of the transaction: the bytes of its reviewed form
//! (`sdp_intents_check_call::vector::ReviewedVector`). The page compares it with the commitment of
//! the review of the text that the owner signed, and the signature with the owner's.

use base64::Engine as _;
use sdp_intents_check_call::vector::{ReviewedVector, SignedVector};
use sdp_intents_message::{MessageVersion, WireMessage};
use sdp_intents_planner::{json::base58, Transaction};
use serde_json::{json, Value};

use crate::verification::{decode_message, DecodedMessage};
use crate::Input;

pub(crate) fn vector_relay_json_answer(bytes: &[u8]) -> Value {
    match inspect(bytes) {
        Ok(value) => value,
        Err(message) => json!({ "error": { "code": "vectorRelay", "message": message } }),
    }
}

fn inspect(bytes: &[u8]) -> Result<Value, String> {
    let input = Input::parse(bytes).map_err(|error| error.to_string())?;
    let decoded = match decode_message(&input).map_err(|error| error.to_string())? {
        DecodedMessage::Fetch(addresses) => {
            return Ok(json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }))
        }
        DecodedMessage::Transaction(decoded) => decoded,
    };
    let transaction = &decoded.transaction;
    let signers = transaction.signers();
    let listed = decoded.wire.signers();
    if listed.len() != signers.len() || !listed.iter().all(|address| signers.contains(address)) {
        return Err("the message header lists another signer set than its instructions".to_owned());
    }

    let signed = SignedVector::split(transaction).map_err(|error| error.to_string())?;
    let co_signers: Vec<String> =
        signers.iter().filter(|address| **address != transaction.fee_payer).map(base58).collect();

    Ok(json!({ "relay": {
        "feePayer": base58(&transaction.fee_payer),
        "coSigners": co_signers,
        "signature": bs58::encode(signed.signature).into_string(),
        "commitment": commitment(&signed.reviewed)?,
    } }))
}

/// The reviewed form as a v1 message at a zero blockhash, in base64. It holds every byte of the
/// form that reaches the chain.
pub(crate) fn commitment(reviewed: &ReviewedVector) -> Result<String, String> {
    let message = WireMessage::compile(reviewed.transaction(), Default::default(), MessageVersion::V1, &[])
        .map_err(|error| error.to_string())?;

    Ok(base64::engine::general_purpose::STANDARD.encode(message.bytes()))
}

/// The commitment of the unsigned transaction that the owner reviews.
pub(crate) fn reviewed_commitment(unsigned: &Transaction) -> Result<String, String> {
    commitment(&ReviewedVector::of_unsigned(unsigned).map_err(|error| error.to_string())?)
}
