use intents_owner_schemes::offchain::{v0_wire, v1_wire, MessageFormat, SIGNING_DOMAIN};
use intents_planner::{Budget, Instruction};

use super::super::SignedTextParts;
use super::*;

const OWNER: [u8; 32] = [7; 32];
const TEXT: &str = "send 1 SOL\nNonce: 1";
const SIGNATURE: [u8; 64] = [4; 64];
/// The tag and the head of an `Execute` request with an empty envelope and a one-byte text.
const UNSIGNED_HEAD: [u8; 8] = [0, 1, 0, 0, 1, 0, 0, 0];

fn call(key: &[u8]) -> VectorTransaction {
    let verify =
        Instruction { program: Address([9; 32]), accounts: Vec::new(), data: [&UNSIGNED_HEAD[..], &[5]].concat() };

    VectorTransaction {
        transaction: Transaction {
            fee_payer: Address([1; 32]),
            instructions: vec![verify],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        },
        text: SignedTextParts { registry: "5".to_owned(), signed: TEXT.to_owned() },
        key: key.to_vec(),
        nonce: [2; 32],
        lane: None,
        new_signers: Vec::new(),
        signature: SignatureSlot::Inline,
    }
}

fn verify_data(transaction: &Transaction) -> Vec<u8> {
    transaction.instructions.first().map(|verify| verify.data.clone()).unwrap_or_default()
}

#[test]
fn the_raw_text_signs_the_text_and_leaves_the_envelope_empty() {
    let call = call(&OWNER);
    let signed = call.signed_text(Vec::new()).unwrap();

    assert_eq!(signed.message(), TEXT.as_bytes());
    assert_eq!(verify_data(&signed.transaction(&SIGNATURE).unwrap()), [&UNSIGNED_HEAD[..], &[5], &SIGNATURE].concat());
    assert_eq!(call.signed_transaction(&SIGNATURE).unwrap(), signed.transaction(&SIGNATURE).unwrap());
}

#[test]
fn an_envelope_follows_the_head_and_heads_the_signed_message() {
    let call = call(&OWNER);

    for wire in [v0_wire(&[3; 32], MessageFormat::RestrictedAscii, &[OWNER]), v1_wire(&[[1; 32], OWNER])] {
        let signed = call.signed_text(wire.clone()).unwrap();
        let length = u16::try_from(wire.len()).unwrap().to_le_bytes();
        let expected = [&[0, 1][..], &length, &[1, 0, 0, 0], &wire, &[5], &SIGNATURE].concat();

        assert_eq!(verify_data(&signed.transaction(&SIGNATURE).unwrap()), expected);
        assert!(signed.message().starts_with(&[&SIGNING_DOMAIN[..], &wire].concat()));
        assert!(signed.message().ends_with(TEXT.as_bytes()));
    }
}

#[test]
fn an_envelope_that_does_not_name_the_owner_or_fit_the_text_is_refused() {
    let call = call(&OWNER);
    let other = call.signed_text(v1_wire(&[[1; 32]])).err();
    let text = SignedTextParts { registry: String::new(), signed: "caf\u{e9}".to_owned() };
    let restricted = VectorTransaction { text, ..call.clone() };
    let ascii = restricted.signed_text(v0_wire(&[3; 32], MessageFormat::RestrictedAscii, &[OWNER])).err();

    assert_eq!(other, Some(SignedTextError::Envelope(EnvelopeError::OwnerNotSigner)));
    assert_eq!(ascii, Some(SignedTextError::Envelope(EnvelopeError::NotInFormat(MessageFormat::RestrictedAscii))));
    assert_eq!(call.signed_text(vec![2]).err(), Some(SignedTextError::Envelope(EnvelopeError::UnknownVersion(2))));
}

#[test]
fn an_ml_dsa_44_owner_signs_only_the_raw_text() {
    let call = call(&[6; 1312]);

    assert_eq!(call.signed_text(v1_wire(&[OWNER])).err(), Some(SignedTextError::RawTextOnly));
    assert_eq!(call.signed_text(Vec::new()).unwrap().message(), TEXT.as_bytes());
}

#[test]
fn each_form_reads_back_as_its_json() {
    let v0 = v0_wire(&[3; 32], MessageFormat::LimitedUtf8, &[OWNER]);
    let read = |wire: &[u8]| signed_form_json(&SignedForm::parse(wire).unwrap());

    assert_eq!(read(&[]), json!({ "kind": "text" }));
    assert_eq!(read(&v0)["format"], 1);
    assert_eq!(read(&v0)["applicationDomain"], base58(&Address([3; 32])));
    assert_eq!(read(&v1_wire(&[OWNER]))["signers"], json!([base58(&Address(OWNER))]));
}

/// A signature buffer holds the signature, so `Verify` keeps it out of its data.
#[test]
fn a_buffered_call_keeps_the_signature_out_of_verify() {
    let buffered =
        VectorTransaction { signature: SignatureSlot::Buffer { writer: Address([4; 32]) }, ..call(&[3; 1_312]) };
    let signed = buffered.signed_text(Vec::new()).unwrap();

    assert_eq!(verify_data(&signed.transaction(&[6; 2_420]).unwrap()), [&UNSIGNED_HEAD[..], &[5]].concat());
}
