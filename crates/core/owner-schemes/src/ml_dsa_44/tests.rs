//! `acvp_sigver.json` holds six ML-DSA-44 cases of NIST ACVP `ML-DSA-sigVer-FIPS204`
//! (`usnistgov/ACVP-Server`, `gen-val/json-files`, `internalProjection.json`), as
//! `blueshift-gg/solana-ml-dsa` keeps them at a3b2f79 in `tests/fixtures`. Each case keeps the fields
//! that a check reads. The round trips sign with `fips204` from a fixed seed.

extern crate std;

use alloc::string::String;
use alloc::vec::Vec;

use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes, Signer};
use serde_json::Value;

use super::*;

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}

fn field(case: &Value, name: &str) -> Vec<u8> {
    unhex(case[name].as_str().unwrap_or_default())
}

fn prepared(public_key: &[u8]) -> PreparedKey {
    VerifyingKey::<false>::ref_from_bytes(public_key).unwrap().prepare()
}

struct Owner {
    public_key: [u8; 1_312],
    signing_key: ml_dsa_44::PrivateKey,
}

impl Owner {
    fn new(seed: u8) -> Self {
        let (public_key, signing_key) = ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);

        Self { public_key: public_key.into_bytes(), signing_key }
    }

    fn sign(&self, message: &[u8]) -> [u8; 2_420] {
        self.signing_key.try_sign_with_seed(&[7; 32], message, &[]).unwrap()
    }
}

#[test]
fn the_acvp_cases_verify_with_a_prepared_key() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("acvp_sigver.json")).unwrap();
    assert_eq!(cases.len(), 6);

    for case in &cases {
        let key = prepared(&field(case, "pk"));
        let signature = field(case, "signature");
        let signature = Signature::ref_from_bytes(&signature).unwrap();
        let message = field(case, "message");
        let verified = match case["interface"].as_str() {
            Some("external") => key.verify_with_context(&message, &field(case, "context"), signature),
            Some("internal") => key.verify_internal(&message, signature),
            other => panic!("no interface {other:?}"),
        };

        assert_eq!(verified.is_ok(), case["testPassed"].as_bool().unwrap(), "{}", case["tcId"]);
    }
}

/// Case 10 has an empty context, which is the only context that an owner signs with.
#[test]
fn the_acvp_case_with_an_empty_context_fails_the_owner_check() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("acvp_sigver.json")).unwrap();
    let case = cases.iter().find(|case| case["tcId"] == 10).unwrap();
    assert_eq!(case["context"].as_str().map(String::from), Some(String::new()));
    assert_eq!(case["testPassed"].as_bool(), Some(false));

    let key = prepared(&field(case, "pk"));
    let signature = field(case, "signature");
    let message = field(case, "message");

    assert_eq!(verify(&key, &[&message], &signature), Err(SchemeError::WrongSignature));
}

#[test]
fn a_fips204_signature_verifies_in_one_part_or_several() {
    let owner = Owner::new(42);
    let signature = owner.sign(b"send 1 SOL\nNonce: 0-abc");
    let key = prepared(&owner.public_key);

    assert_eq!(verify(&key, &[b"send 1 SOL\nNonce: 0-abc"], &signature), Ok(()));
    assert_eq!(verify(&key, &[b"send 1 SOL", b"\n", b"", b"Nonce: 0-abc"], &signature), Ok(()));
}

#[test]
fn another_message_key_or_signature_fails() {
    let (owner, other) = (Owner::new(42), Owner::new(43));
    let signature = owner.sign(b"text");
    let mut flipped = signature;
    flipped[100] ^= 1;
    let key = prepared(&owner.public_key);
    let other_key = prepared(&other.public_key);

    assert_eq!(verify(&key, &[b"text."], &signature), Err(SchemeError::WrongSignature));
    assert_eq!(verify(&key, &[b"text"], &flipped), Err(SchemeError::WrongSignature));
    assert_eq!(verify(&other_key, &[b"text"], &signature), Err(SchemeError::WrongSignature));
    assert_eq!(verify(&key, &[b"text"], &signature[..64]), Err(SchemeError::WrongSignature));
}

#[test]
fn a_partial_or_misplaced_prepared_key_is_no_key() {
    let key = prepared(&Owner::new(42).public_key);
    let bytes = &key.as_bytes()[..];

    assert!(PreparedKey::ref_from_bytes(&bytes[..PreparedKey::BYTE_LEN - 1]).is_err());
    assert!(PreparedKey::ref_from_bytes(&[bytes, &[0]].concat()[1..]).is_err());
    assert!(PreparedKey::ref_from_bytes(&[]).is_err());
}

#[test]
fn the_public_key_verifies_what_the_owner_signed_and_nothing_else() {
    let owner = Owner::new(3);
    let signature = owner.sign(b"send one SOL");

    assert_eq!(verify_public_key(&owner.public_key, b"send one SOL", &signature), Ok(()));
    assert_eq!(verify_public_key(&owner.public_key, b"send two SOL", &signature), Err(SchemeError::WrongSignature));
    assert_eq!(verify_public_key(&owner.public_key[1..], b"send one SOL", &signature), Err(SchemeError::WrongKey));
    assert_eq!(crate::Scheme::MlDsa44.verify(&owner.public_key, b"send one SOL", &signature), Ok(()));
    assert_eq!(
        crate::Scheme::MlDsa44.verify(&owner.public_key, b"send two SOL", &signature),
        Err(SchemeError::WrongSignature)
    );
}

/// The wallet signer of `packages/owner-keys` made these signatures with Noble.
#[test]
fn the_wallet_signatures_verify_with_the_key_and_with_its_prepared_form() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../packages/owner-keys/src/signers/fixtures/ml-dsa-44-signatures.json"
    ))
    .unwrap();
    let public_key = field(&fixture, "publicKey");
    let key = prepared(&public_key);
    let entries = fixture["signed"].as_array().unwrap();
    assert_eq!(entries.len(), 2);

    for entry in entries {
        let text = entry["text"].as_str().unwrap().as_bytes();
        let signature = field(entry, "signature");
        let other_text = [text, b"."].concat();

        assert_eq!(verify_public_key(&public_key, text, &signature), Ok(()));
        assert_eq!(verify(&key, &[text], &signature), Ok(()));
        assert_eq!(verify_public_key(&public_key, &other_text, &signature), Err(SchemeError::WrongSignature));
        assert_eq!(verify(&key, &[&other_text], &signature), Err(SchemeError::WrongSignature));
    }
}
