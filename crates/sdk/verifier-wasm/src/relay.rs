//! A submitted Vector transaction as a page reads it before a key that the page generated signs it.
//! The answer holds the commitment of the transaction: the bytes of its reviewed form
//! (`intents_check_call::vector::ReviewedVector`). The page compares it with the commitment of
//! the review of the text that the owner signed, and the signature with the owner's.
//!
//! The request names the cluster and the wallet that the page reviewed. The wallet's identity on
//! chain gives the scheme, and the chain gives the signature buffer, so the service chooses neither.

use base64::Engine as _;
use intents_check_call::vector::{
    HeldSignature, ReviewedVector, SignedVector, SlotAccount, VectorPrograms, VectorWallet,
};
use intents_message::{MessageVersion, WireMessage};
use intents_planner::{json::base58, Transaction};
use intents_spec::chain::cluster::Cluster;
use serde_json::{json, Value};

use crate::review::{address, text};
use crate::verification::{decode_message, DecodedMessage};
use crate::Input;

pub(crate) fn vector_relay_json_answer(bytes: &[u8]) -> Value {
    match inspect(bytes) {
        Ok(value) => value,
        Err(message) => json!({ "error": { "code": "vectorRelay", "message": message } }),
    }
}

fn fetch(addresses: &[intents_spec::Address]) -> Value {
    json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() })
}

fn inspect(bytes: &[u8]) -> Result<Value, String> {
    let mut input = Input::parse(bytes).map_err(|error| error.to_string())?;
    let request: Value = serde_json::from_slice(&input.message).map_err(|error| error.to_string())?;
    input.message = base64::engine::general_purpose::STANDARD
        .decode(text(&request, "message")?)
        .map_err(|error| error.to_string())?;
    let cluster =
        Cluster::from_name(text(&request, "cluster")?).ok_or("the request names a cluster without a Vector build")?;
    let vector = address(&request, "wallet")?;
    let decoded = match decode_message(&input).map_err(|error| error.to_string())? {
        DecodedMessage::Fetch(addresses) => return Ok(fetch(&addresses)),
        DecodedMessage::Transaction(decoded) => decoded,
    };
    let transaction = &decoded.transaction;
    let signers = transaction.signers();
    let listed = decoded.wire.signers();
    if listed.len() != signers.len() || !listed.iter().all(|address| signers.contains(address)) {
        return Err("the message header lists another signer set than its instructions".to_owned());
    }

    let slot = HeldSignature::buffer_slot(transaction);
    let missing = input.missing([vector].into_iter().chain(slot));
    if !missing.is_empty() {
        return Ok(fetch(&missing));
    }

    let account = input.account(&vector).flatten().ok_or("the Vector wallet does not exist")?;
    let wallet = VectorWallet::read(VectorPrograms::for_cluster(cluster), vector, account.owner, &account.data)?;
    let slot_account = slot
        .and_then(|address| input.account(&address).flatten())
        .map(|account| SlotAccount { owner: account.owner, data: &account.data });
    let held = HeldSignature::locate(&wallet, transaction, slot_account).map_err(|error| error.to_string())?;
    let signed = SignedVector::split(transaction, &held).map_err(|error| error.to_string())?;
    let co_signers: Vec<String> =
        signers.iter().filter(|address| **address != transaction.fee_payer).map(base58).collect();

    Ok(json!({ "relay": {
        "feePayer": base58(&transaction.fee_payer),
        "coSigners": co_signers,
        "signature": bs58::encode(signed.signature).into_string(),
        "signatureBuffer": held.buffer().as_ref().map(base58),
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
