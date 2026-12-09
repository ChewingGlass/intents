//! An owner's signature checked by its kind, for `@sdp/intents-verifier`'s `ownerSignature`. The
//! module links `owner-schemes`, so a page checks each scheme with the code that the bunker runs.
//!
//! The input is JSON: `{ "kind": u8, "identity": base58, "message": base64, "signature": base64 }`.
//! `identity` is the 32 bytes in `BunkerV2.owner`. A stored-key scheme records a hash of its key
//! there, so its key comes in `storedKey`. Ed25519 has no stored key and refuses one. The output is
//! `{ "verified": true }`, or `{ "error": { code, message } }`.

use std::fmt;

use base64::Engine as _;
use sdp_intents_owner_schemes::{Ed25519, OwnerKind, OwnerSignature, UnknownKind};
use sdp_intents_planner::json::from_base58;
use serde_json::{json, Value};

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    BadInput(String),
    UnknownKind(u8),
    WrongSignature,
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::BadInput(_) => "badInput",
            Self::UnknownKind(_) => "unknownOwnerKind",
            Self::WrongSignature => "wrongOwnerSignature",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadInput(message) => formatter.write_str(message),
            Self::UnknownKind(kind) => {
                write!(formatter, "a signature of owner kind {kind}, which the verifier does not check")
            }
            Self::WrongSignature => formatter.write_str("a signature that does not verify over the bytes it signed"),
        }
    }
}

pub(crate) fn owner_signature_json(input: &[u8]) -> Value {
    match verify(input) {
        Ok(()) => json!({ "verified": true }),
        Err(refusal) => json!({ "error": { "code": refusal.code(), "message": refusal.to_string() } }),
    }
}

fn verify(input: &[u8]) -> Result<(), Refusal> {
    let request: Value = serde_json::from_slice(input).map_err(|error| Refusal::BadInput(error.to_string()))?;
    let field = |name: &str| {
        request.get(name).and_then(Value::as_str).ok_or_else(|| Refusal::BadInput(format!("the input has no {name}")))
    };
    let base64 = |name: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(field(name)?)
            .map_err(|error| Refusal::BadInput(format!("{name}: {error}")))
    };

    let kind = request
        .get("kind")
        .and_then(Value::as_u64)
        .and_then(|kind| u8::try_from(kind).ok())
        .ok_or_else(|| Refusal::BadInput("the input has no kind byte".into()))?;
    let identity = from_base58(field("identity")?)
        .ok_or_else(|| Refusal::BadInput("the identity is not a base58 address".into()))?;
    let message = base64("message")?;
    let signature = base64("signature")?;
    let stored_key = request.get("storedKey");
    let signed = OwnerSignature::new(kind, &signature);

    let checked = match OwnerKind::try_from(kind).map_err(|UnknownKind| Refusal::UnknownKind(kind))? {
        OwnerKind::Ed25519 if stored_key.is_some() => {
            return Err(Refusal::BadInput("an Ed25519 owner has no stored key".into()));
        }
        OwnerKind::Ed25519 => signed.verify::<Ed25519>(&identity.0, &[&message]),
    };

    checked.map_err(|_| Refusal::WrongSignature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_owner_schemes::OwnerScheme as _;
    use sdp_intents_planner::json::base58;
    use sdp_intents_spec::Address;

    /// RFC 8032, section 7.1, test 2: the one-byte message `0x72`.
    const KEY: [u8; 32] = [
        0x3d, 0x40, 0x17, 0xc3, 0xe8, 0x43, 0x89, 0x5a, 0x92, 0xb7, 0x0a, 0xa7, 0x4d, 0x1b, 0x7e, 0xbc, 0x9c, 0x98,
        0x2c, 0xcf, 0x2e, 0xc4, 0x96, 0x8c, 0xc0, 0xcd, 0x55, 0xf1, 0x2a, 0xf4, 0x66, 0x0c,
    ];
    const SIGNATURE: [u8; 64] = [
        0x92, 0xa0, 0x09, 0xa9, 0xf0, 0xd4, 0xca, 0xb8, 0x72, 0x0e, 0x82, 0x0b, 0x5f, 0x64, 0x25, 0x40, 0xa2, 0xb2,
        0x7b, 0x54, 0x16, 0x50, 0x3f, 0x8f, 0xb3, 0x76, 0x22, 0x23, 0xeb, 0xdb, 0x69, 0xda, 0x08, 0x5a, 0xc1, 0xe4,
        0x3e, 0x15, 0x99, 0x6e, 0x45, 0x8f, 0x36, 0x13, 0xd0, 0xf1, 0x1d, 0x8c, 0x38, 0x7b, 0x2e, 0xae, 0xb4, 0x30,
        0x2a, 0xee, 0xb0, 0x0d, 0x29, 0x16, 0x12, 0xbb, 0x0c, 0x00,
    ];

    fn answer(kind: u8, message: &[u8], signature: &[u8]) -> Value {
        let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let input = json!({
            "kind": kind,
            "identity": base58(&Address(KEY)),
            "message": base64(message),
            "signature": base64(signature),
        });

        owner_signature_json(input.to_string().as_bytes())
    }

    #[test]
    fn an_ed25519_signature_verifies_over_the_bytes_it_signed() {
        assert_eq!(answer(Ed25519::KIND, &[0x72], &SIGNATURE), json!({ "verified": true }));
        assert_eq!(answer(Ed25519::KIND, &[0x73], &SIGNATURE)["error"]["code"], "wrongOwnerSignature");
        assert_eq!(answer(Ed25519::KIND, &[0x72], &SIGNATURE[..63])["error"]["code"], "wrongOwnerSignature");
    }

    #[test]
    fn a_kind_that_no_scheme_checks_is_refused() {
        assert_eq!(
            answer(1, &[0x72], &SIGNATURE)["error"],
            json!({
                "code": "unknownOwnerKind",
                "message": "a signature of owner kind 1, which the verifier does not check",
            })
        );
    }

    #[test]
    fn a_malformed_input_is_refused() {
        let no_kind = json!({ "identity": base58(&Address(KEY)), "message": "", "signature": "" });
        let wide_kind = json!({ "kind": 256, "identity": base58(&Address(KEY)), "message": "", "signature": "" });
        let no_identity = json!({ "kind": 0, "message": "", "signature": "" });
        let stored_key =
            json!({ "kind": 0, "identity": base58(&Address(KEY)), "message": "", "signature": "", "storedKey": "" });

        for input in [no_kind, wide_kind, no_identity, stored_key] {
            assert_eq!(owner_signature_json(input.to_string().as_bytes())["error"]["code"], "badInput");
        }
    }
}
