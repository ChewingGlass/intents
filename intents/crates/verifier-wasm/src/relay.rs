use sdp_intents_check_call::bunker::execute_accounts::SIGNATURE_BUFFER;
use sdp_intents_check_call::bunker::{RelayedCall, RelayedSignature, TextSignature, BUNKER_PROGRAM};
use sdp_intents_check_call::relay_payer::misplaced_fee_payer;
use sdp_intents_message::{MessageVersion, WireMessage};
use sdp_intents_planner::{json::base58, Transaction};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

use crate::verification::{decode_message, DecodedMessage};
use crate::Input;

pub(crate) fn relay_json_answer(bytes: &[u8]) -> Value {
    match inspect(bytes) {
        Ok(value) => value,
        Err(message) => json!({ "error": { "code": "bunkerRelay", "message": message } }),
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

    if !transaction.instructions.iter().any(|instruction| instruction.program == BUNKER_PROGRAM) {
        return Ok(json!({ "relay": null }));
    }

    check_wire(&decoded.wire, transaction)?;
    let call = bunker_call(transaction)?;
    let co_signers = transaction.signers().into_iter().filter(|address| *address != transaction.fee_payer);
    let bytes = |value: &[u8]| bs58::encode(value).into_string();
    let (signature, buffer) = match &call.signature {
        RelayedSignature::Args(signature) => (Some(bytes(signature.as_signature().bytes())), None),
        RelayedSignature::Buffer { buffer } => (None, Some(base58(buffer))),
    };

    Ok(json!({ "relay": {
        "bunker": base58(&call.bunker),
        "vault": base58(&call.vault),
        "vaultIndex": call.vault_index,
        "openOwner": call.open.map(|open| base58(&open.owner)),
        "openCreateKey": call.open.map(|open| base58(&open.create_key)),
        "feePayer": base58(&transaction.fee_payer),
        "coSigners": co_signers.collect::<Vec<Address>>().iter().map(base58).collect::<Vec<_>>(),
        "signature": signature,
        "signatureBuffer": buffer,
        "commitment": commitment(transaction)?,
    } }))
}

pub(crate) fn bunker_call(transaction: &Transaction) -> Result<RelayedCall, String> {
    let call = RelayedCall::parse(transaction)?;

    for instruction in transaction.instructions.iter().filter(|instruction| !instruction.is_budget()) {
        if let Some(position) = misplaced_fee_payer(instruction, &transaction.fee_payer) {
            return Err(format!(
                "a bunker instruction uses the fee payer outside its payer roles at account {position}"
            ));
        }
    }

    Ok(call)
}

pub(crate) fn check_wire(wire: &WireMessage, transaction: &Transaction) -> Result<(), String> {
    let signers = transaction.signers();
    let required = wire.signers();
    if wire.version() != MessageVersion::V1
        || transaction.priority_fee_lamports != 0
        || required.len() != signers.len()
        || !required.iter().all(|address| signers.contains(address))
    {
        return Err("the bunker message has an unsupported version, fee, or signer set".to_owned());
    }

    Ok(())
}

/// The transaction as the owner reviewed it: [`TextSignature::unsigned`] in the execute's args in place
/// of what the owner signed, and of a signature buffer. An execute that reads a buffer then has the
/// commitment of the same execute with the signature in its args.
pub(crate) fn commitment(transaction: &Transaction) -> Result<String, String> {
    use base64::Engine as _;

    let call = RelayedCall::parse(transaction)?;
    let mut unsigned = transaction.clone();
    let execute = unsigned
        .instructions
        .iter_mut()
        .rev()
        .find(|instruction| !instruction.is_budget())
        .ok_or("the relay has no execute")?;
    execute.data.truncate(call.unsigned_len);
    execute.data.extend_from_slice(&TextSignature::unsigned().execute_tail()?);
    if let Some(buffer) = execute.accounts.get_mut(SIGNATURE_BUFFER) {
        *buffer =
            sdp_intents_planner::AccountMeta { address: BUNKER_PROGRAM, role: sdp_intents_spec::AccountRole::Readonly };
    }
    let message = WireMessage::compile(&unsigned, Default::default(), MessageVersion::V1, &[])
        .map_err(|error| error.to_string())?;

    Ok(base64::engine::general_purpose::STANDARD.encode(message.bytes()))
}
