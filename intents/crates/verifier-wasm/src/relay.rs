use sdp_intents_check_call::bunker::execute_accounts::SIGNATURE_BUFFER;
use sdp_intents_check_call::bunker::{LoneOpen, RelayedCall, RelayedSignature, TextSignature, BUNKER_PROGRAM};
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
    if let Some(open) = LoneOpen::parse(transaction)? {
        return lone_open(&decoded.wire, transaction, &open);
    }

    let call = bunker_call(transaction)?;
    let co_signers = transaction.signers().into_iter().filter(|address| *address != transaction.fee_payer);
    let bytes = |value: &[u8]| bs58::encode(value).into_string();
    let (signature, buffer) = match &call.signature {
        RelayedSignature::Args(signature) => (Some(bytes(signature.as_signature().bytes())), None),
        RelayedSignature::Buffer { buffer } => (None, Some(base58(buffer))),
    };

    Ok(json!({ "relay": {
        "kind": "execute",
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

/// A lone open that its owner signed (`LoneOpen::signed_by_owner`). The page matches the owner, the
/// vault and the signature with its own approval of the open, because the canonical open leaves no
/// other byte to choose but the blockhash. So the answer has no commitment and no buffer.
fn lone_open(wire: &WireMessage, transaction: &Transaction, open: &LoneOpen<'_>) -> Result<Value, String> {
    let opened = open.signed_by_owner(wire, transaction)?;
    let signature = bs58::encode(open.signed.signature.signature.bytes()).into_string();

    Ok(json!({ "relay": {
        "kind": "open",
        "bunker": base58(&opened.bunker()),
        "vault": base58(&opened.vault()),
        "vaultIndex": opened.vault_index(),
        "openOwner": base58(&open.open.owner),
        "openCreateKey": base58(&open.open.create_key),
        "feePayer": base58(&transaction.fee_payer),
        "coSigners": [base58(&open.open.create_key)],
        "signature": signature,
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

#[cfg(test)]
mod tests {
    use sdp_intents_check_call::bunker::{
        open_text, open_transaction, BunkerAddresses, BunkerOpen, OwnerKind, SignedOpen, TextSignature,
    };
    use sdp_intents_planner::{AccountMeta, Instruction};
    use sdp_intents_spec::AccountRole;
    use solana_keypair::Keypair;
    use solana_signer::Signer as _;

    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);

    fn address(keypair: &Keypair) -> Address {
        Address(keypair.pubkey().to_bytes())
    }

    /// The owner's signature of the devnet open text of the bunker of `create_key`.
    fn signs_open(owner: &Keypair, create_key: &Address) -> [u8; 64] {
        owner.sign_message(open_text(create_key, "devnet").unwrap().as_bytes()).into()
    }

    /// The relay answer of the canonical open of `owner` for the bunker of `create_key`, with
    /// `signature` and the instructions of `extra` after it.
    fn answer(owner: Address, create_key: Address, signature: &[u8; 64], extra: &[Instruction]) -> Value {
        let signed = SignedOpen { kind: OwnerKind::Ed25519, signature: TextSignature::ed25519_text(signature) };
        let mut transaction = open_transaction(FEE_PAYER, &BunkerOpen { create_key, owner, signed }).unwrap();
        transaction.instructions.extend_from_slice(extra);
        let wire = WireMessage::compile(&transaction, Default::default(), MessageVersion::V1, &[]).unwrap();

        relay_json_answer(&crate::tests::encoded(wire.bytes(), &[]))
    }

    /// The page reads the canonical open that the owner signed as an open of the create key's bunker,
    /// with the owner's signature and the create key as its only co-signer.
    #[test]
    fn the_canonical_open_that_its_owner_signed_is_an_open() {
        let (owner, create_key) = (Keypair::new(), address(&Keypair::new()));
        let signature = signs_open(&owner, &create_key);
        let opened = BunkerAddresses::opened_by(&create_key).unwrap();

        assert_eq!(
            answer(address(&owner), create_key, &signature, &[]),
            json!({ "relay": {
                "kind": "open",
                "bunker": base58(&opened.bunker()),
                "vault": base58(&opened.vault()),
                "vaultIndex": 0,
                "openOwner": base58(&address(&owner)),
                "openCreateKey": base58(&create_key),
                "feePayer": base58(&FEE_PAYER),
                "coSigners": [base58(&create_key)],
                "signature": bs58::encode(signature).into_string(),
            } })
        );
    }

    /// An open beside another instruction, an open whose owner did not sign its text, and an open of
    /// another owner with this owner's signature are refused.
    #[test]
    fn an_open_of_another_owner_text_or_shape_is_refused() {
        let (owner, create_key) = (Keypair::new(), address(&Keypair::new()));
        let signature = signs_open(&owner, &create_key);
        let refused = |answer: Value| answer["error"]["code"] == "bunkerRelay";

        let extra = Instruction {
            program: Address([9; 32]),
            accounts: vec![AccountMeta { address: FEE_PAYER, role: AccountRole::Readonly }],
            data: vec![1],
        };
        assert!(refused(answer(address(&owner), create_key, &signature, &[extra])));

        let other_key = address(&Keypair::new());
        assert!(refused(answer(address(&owner), other_key, &signature, &[])));

        let other_text = owner.sign_message(b"open another bunker").into();
        let answered = answer(address(&owner), create_key, &other_text, &[]);
        assert!(
            answered["error"]["message"].as_str().is_some_and(|message| message.contains("open text")),
            "{answered}"
        );

        assert!(refused(answer(address(&Keypair::new()), create_key, &signature, &[])));
    }
}
