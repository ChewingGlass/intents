//! The JSON shapes of planner values that more than one caller reads or writes: a shielded
//! statement, a verified transaction, and a provider's signatures.

use serde_json::{json, Map, Value};

use intents_spec::{Address, ShieldedProtocol};

use crate::{ProviderSignature, ShieldedLeg, ShieldedSpend, VerifiedIntent, VerifiedTransaction};

/// A shielded statement (`DESIGN.md`, 4.17): the protocol, the circuit pin, the spender, the notes
/// that the spend creates, and its public deposits and withdrawals.
pub fn spend_json(spend: &ShieldedSpend) -> Value {
    let protocol = match spend.protocol {
        ShieldedProtocol::PrivacyRings => "privacy-rings",
    };
    let notes: Vec<Value> = spend
        .notes
        .iter()
        .map(|note| {
            json!({
                "owner": base58(&note.owner),
                "asset": base58(&note.asset),
                "amount": note.amount.to_string(),
                "data": hex(&note.data),
            })
        })
        .collect();
    let legs = |legs: &[ShieldedLeg]| -> Vec<Value> {
        legs.iter()
            .map(|leg| json!({ "account": base58(&leg.account), "asset": base58(&leg.asset), "amount": leg.amount.to_string() }))
            .collect()
    };

    json!({
        "protocol": protocol,
        "circuit": {
            "publisher": base58(&spend.circuit.id.publisher),
            "name": spend.circuit.name,
            "version": spend.circuit.id.version.to_string(),
            "provingKeys": hex(&spend.circuit.proving_keys),
        },
        "spender": base58(&spend.spender),
        "notes": notes,
        "deposits": legs(&spend.deposits),
        "withdrawals": legs(&spend.withdrawals),
    })
}

/// What a transaction proves to its signer: its message, the position of each intent's
/// `execute`, and the instructions that no intent covers.
pub fn verified_json(verified: &VerifiedTransaction) -> Map<String, Value> {
    let intent = |intent: &VerifiedIntent| {
        json!({
            "verify": intent.verify,
            "spend": intent.spend.as_ref().map(spend_json),
        })
    };
    let fields = [
        ("message", json!(verified.message)),
        ("intents", verified.intents.iter().map(intent).collect()),
        ("unverified", json!(verified.unverified)),
    ];

    fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// The `presigned` list of a plan of a provider's transaction: each entry's base58 address and
/// signature. An absent list is empty.
pub fn presigned_from_json(listed: Option<&Value>) -> Result<Vec<ProviderSignature>, &'static str> {
    const WRONG: &str = "each `presigned` entry has a base58 address and signature";

    let Some(listed) = listed else {
        return Ok(Vec::new());
    };

    listed
        .as_array()
        .ok_or("`presigned` is a list")?
        .iter()
        .map(|entry| {
            let decode =
                |key: &str| entry.get(key).and_then(Value::as_str).and_then(|text| bs58::decode(text).into_vec().ok());
            let signer = decode("address").and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()).ok_or(WRONG)?;
            let signature = decode("signature").and_then(|bytes| <[u8; 64]>::try_from(bytes).ok()).ok_or(WRONG)?;

            Ok(ProviderSignature { signer: Address(signer), signature })
        })
        .collect()
}

pub use intents_render::base58;

/// The address that `text` names in base58, or `None` when it names no 32 bytes.
pub fn from_base58(text: &str) -> Option<Address> {
    bs58::decode(text).into_vec().ok()?.try_into().ok().map(Address)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bytes that `text` names in hex, or `None` when it is not hex. Each byte is two hex digits, so
/// one text names one byte string.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let (pairs, odd) = text.as_bytes().as_chunks::<2>();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let byte = |[high, low]: &[u8; 2]| u8::try_from(digit(*high)?.checked_mul(16)?.checked_add(digit(*low)?)?).ok();

    odd.is_empty().then(|| pairs.iter().map(byte).collect()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_presigned_entries_and_refuses_a_malformed_one() {
        let signer = Address([4; 32]);
        let entry = json!([{ "address": base58(&signer), "signature": bs58::encode([9u8; 64]).into_string() }]);

        assert_eq!(presigned_from_json(Some(&entry)), Ok(vec![ProviderSignature { signer, signature: [9; 64] }]));
        assert_eq!(presigned_from_json(None), Ok(Vec::new()));
        assert!(presigned_from_json(Some(&json!([{ "address": "x" }]))).is_err());
        assert!(presigned_from_json(Some(&json!({}))).is_err());
    }

    #[test]
    fn hex_reads_back_and_refuses_a_sign_or_an_odd_digit() {
        assert_eq!(from_hex(&hex(&[0, 0xab, 0xff])), Some(vec![0, 0xab, 0xff]));
        assert_eq!(from_hex("0F"), Some(vec![15]));
        assert_eq!(from_hex("+f"), None);
        assert_eq!(from_hex("abc"), None);
    }
}
