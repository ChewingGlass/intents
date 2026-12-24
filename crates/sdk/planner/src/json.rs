//! The JSON shapes of planner values that more than one caller reads or writes: a shielded
//! statement, a verified transaction, and a provider's signatures.

use serde::Deserialize as _;
use serde_json::{json, Map, Value};

use intents_spec::Address;

use crate::wire::SpendJson;
use crate::{ProviderSignature, ShieldedSpend, VerifiedIntent, VerifiedTransaction};

/// A shielded statement, as [`SpendJson`] writes it.
pub fn spend_json(spend: &ShieldedSpend) -> Value {
    json!(SpendJson::from(spend))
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
    let listed = listed.map(Vec::<ProviderSignature>::deserialize).transpose();

    listed.map(Option::unwrap_or_default).map_err(|_| "each `presigned` entry has a base58 address and signature")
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
