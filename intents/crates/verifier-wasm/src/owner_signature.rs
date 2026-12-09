//! An owner's signature checked by its kind, for `@sdp/intents-verifier`'s `ownerSignature`. The
//! module links `owner-schemes`, so a page checks each scheme with the code that the bunker runs.
//!
//! The input is JSON: `{ "kind": u8, "identity": base58, "message": base64, "signature": base64 }`.
//! `identity` is the 32 bytes in `BunkerV2.owner`. A stored-key scheme records a hash of its key
//! there, so its key comes in `storedKey`, the base64 public key that the key account holds. The
//! module prepares that key in memory as the bunker prepares it, and checks that its SHA-256 is the
//! identity. Ed25519 has no stored key and refuses one. The output is `{ "verified": true }`, or
//! `{ "error": { code, message } }`.

use std::fmt;

use base64::Engine as _;
use sdp_intents_owner_schemes::ml_dsa_44::PreparedKeyBuf;
use sdp_intents_owner_schemes::{Ed25519, MlDsa44, OwnerKind, OwnerSignature, UnknownKind};
use sdp_intents_planner::json::from_base58;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    BadInput(String),
    UnknownKind(u8),
    WrongSignature,
    WrongStoredKey,
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::BadInput(_) => "badInput",
            Self::UnknownKind(_) => "unknownOwnerKind",
            Self::WrongSignature | Self::WrongStoredKey => "wrongOwnerSignature",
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
            Self::WrongStoredKey => formatter.write_str("a stored key that is not the key of the identity"),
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
    let stored_key = request.get("storedKey").is_some().then(|| base64("storedKey")).transpose()?;
    let signed = OwnerSignature::new(kind, &signature);

    let checked = match (OwnerKind::try_from(kind).map_err(|UnknownKind| Refusal::UnknownKind(kind))?, stored_key) {
        (OwnerKind::Ed25519, Some(_)) => return Err(Refusal::BadInput("an Ed25519 owner has no stored key".into())),
        (OwnerKind::Ed25519, None) => signed.verify::<Ed25519>(&identity.0, &[&message]),
        (OwnerKind::MlDsa44, None) => return Err(Refusal::BadInput("an ML-DSA-44 owner needs its stored key".into())),
        (OwnerKind::MlDsa44, Some(public_key)) => {
            if <[u8; 32]>::from(Sha256::digest(&public_key)) != identity.0 {
                return Err(Refusal::WrongStoredKey);
            }

            let prepared = PreparedKeyBuf::prepare(&public_key).map_err(|_| Refusal::WrongStoredKey)?;
            let identity = prepared.identity().map_err(|_| Refusal::WrongStoredKey)?;
            signed.verify::<MlDsa44>(identity, &[&message])
        }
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
            answer(2, &[0x72], &SIGNATURE)["error"],
            json!({
                "code": "unknownOwnerKind",
                "message": "a signature of owner kind 2, which the verifier does not check",
            })
        );
    }

    /// An ML-DSA-44 owner from a fixed seed, as the bunker records it: the SHA-256 of its key.
    struct KeyOwner {
        public_key: [u8; 1_312],
        signing_key: fips204::ml_dsa_44::PrivateKey,
    }

    impl KeyOwner {
        fn new(seed: u8) -> Self {
            use fips204::traits::{KeyGen as _, SerDes as _};
            let (public_key, signing_key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);

            Self { public_key: public_key.into_bytes(), signing_key }
        }

        fn sign(&self, message: &[u8]) -> [u8; 2_420] {
            use fips204::traits::Signer as _;

            self.signing_key.try_sign_with_seed(&[7; 32], message, &[]).unwrap()
        }

        fn answer(&self, stored_key: &[u8], message: &[u8], signature: &[u8]) -> Value {
            let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
            let input = json!({
                "kind": MlDsa44::KIND,
                "identity": base58(&Address(Sha256::digest(self.public_key).into())),
                "message": base64(message),
                "signature": base64(signature),
                "storedKey": base64(stored_key),
            });

            owner_signature_json(input.to_string().as_bytes())
        }
    }

    #[test]
    fn an_ml_dsa_44_signature_verifies_with_the_key_that_the_identity_names() {
        let (owner, other) = (KeyOwner::new(42), KeyOwner::new(43));
        let signature = owner.sign(b"send 1 SOL");

        assert_eq!(owner.answer(&owner.public_key, b"send 1 SOL", &signature), json!({ "verified": true }));
        assert_eq!(owner.answer(&owner.public_key, b"send 2 SOL", &signature)["error"]["code"], "wrongOwnerSignature");
        assert_eq!(
            owner.answer(&owner.public_key, b"send 1 SOL", &other.sign(b"send 1 SOL"))["error"]["code"],
            "wrongOwnerSignature"
        );
        assert_eq!(
            owner.answer(&other.public_key, b"send 1 SOL", &signature)["error"],
            json!({
                "code": "wrongOwnerSignature",
                "message": "a stored key that is not the key of the identity",
            })
        );
    }

    #[test]
    fn an_ml_dsa_44_owner_without_its_stored_key_is_refused() {
        let owner = KeyOwner::new(42);
        let input = json!({
            "kind": MlDsa44::KIND,
            "identity": base58(&Address(Sha256::digest(owner.public_key).into())),
            "message": "",
            "signature": "",
        });

        assert_eq!(owner_signature_json(input.to_string().as_bytes())["error"]["code"], "badInput");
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
