use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use proptest::prelude::*;

use super::*;
use crate::{derivation_message, DERIVATION_DOMAIN, DERIVATION_PAYLOAD};

const OWNER: [u8; 32] = [7; 32];
const OTHER: [u8; 32] = [9; 32];
const DOMAIN: [u8; 32] = [3; 32];
const TEXT: &str = "send 1 USDC to bob\nNonce: 0-abc";

/// The whole message that `wire` and `text` make for the owner.
fn signed(wire: &[u8], text: &str) -> Vec<u8> {
    let form = SignedForm::parse(wire).unwrap();

    form.preamble(&OWNER, &[text.as_bytes()]).unwrap().message(&[text.as_bytes()])
}

#[test]
fn a_v0_message_has_the_spec_layout() {
    let wire = v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OWNER]);
    let expected = [&b"\xffsolana offchain"[..], &[0], &DOMAIN, &[1], &[1], &OWNER, &[31, 0], TEXT.as_bytes()].concat();

    assert_eq!(wire.len(), 67);
    assert_eq!(signed(&wire, TEXT), expected);
    assert_eq!(expected.get(0x11..0x31), Some(DOMAIN.as_slice()));
    assert_eq!(expected.get(0x31..0x33), Some([1, 1].as_slice()));
    assert_eq!(expected.get(0x33..0x53), Some(OWNER.as_slice()));
}

#[test]
fn a_v1_message_has_the_spec_layout() {
    let wire = v1_wire(&[OWNER, OTHER]);
    let expected = [&b"\xffsolana offchain"[..], &[1], &[2], &OWNER, &OTHER, TEXT.as_bytes()].concat();

    assert_eq!(signed(&wire, TEXT), expected);
}

/// The private bunker's key derivation signs the same v0 layout.
#[test]
fn the_derivation_message_is_a_v0_message() {
    let payload = core::str::from_utf8(DERIVATION_PAYLOAD).unwrap();
    let wire = v0_wire(&DERIVATION_DOMAIN, MessageFormat::RestrictedAscii, &[OWNER]);

    assert_eq!(signed(&wire, payload), derivation_message(&sdp_intents_spec::Address(OWNER)));
}

#[test]
fn the_raw_text_has_no_preamble() {
    let form = SignedForm::of_signed(TEXT.as_bytes(), TEXT, &OWNER).unwrap();

    assert_eq!(form, SignedForm::Text);
    assert!(form.wire().is_empty());
    assert_eq!(form.preamble(&OWNER, &[TEXT.as_bytes()]).unwrap().message(&[TEXT.as_bytes()]), TEXT.as_bytes());
}

#[test]
fn a_signed_envelope_of_the_text_reads_back_its_wire() {
    for wire in [v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OTHER, OWNER]), v1_wire(&[OWNER])] {
        let message = signed(&wire, TEXT);

        assert_eq!(SignedForm::of_signed(&message, TEXT, &OWNER).unwrap().wire(), wire.as_slice());
    }
}

#[test]
fn an_envelope_of_another_text_is_refused() {
    let message = signed(&v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OWNER]), "send 2 USDC to bob");

    assert_eq!(SignedForm::of_signed(&message, TEXT, &OWNER), Err(EnvelopeError::OtherText));
}

#[test]
fn a_wrong_length_is_refused() {
    let mut message = signed(&v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OWNER]), TEXT);
    message[0x53] = message[0x53].wrapping_add(1);

    assert_eq!(SignedForm::of_signed(&message, TEXT, &OWNER), Err(EnvelopeError::WrongContentLength));
}

#[test]
fn an_envelope_that_does_not_name_the_owner_is_refused() {
    for wire in [v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OTHER]), v1_wire(&[OTHER])] {
        let form = SignedForm::parse(&wire).unwrap();
        let message = form.preamble(&OTHER, &[TEXT.as_bytes()]).unwrap().message(&[TEXT.as_bytes()]);

        assert_eq!(form.preamble(&OWNER, &[TEXT.as_bytes()]), Err(EnvelopeError::OwnerNotSigner));
        assert_eq!(SignedForm::of_signed(&message, TEXT, &OWNER), Err(EnvelopeError::OwnerNotSigner));
    }
}

#[test]
fn an_unknown_version_or_format_is_refused() {
    let mut v2 = v1_wire(&[OWNER]);
    v2[0] = 2;
    let mut format_3 = v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OWNER]);
    format_3[33] = 3;

    assert_eq!(SignedForm::parse(&v2), Err(EnvelopeError::UnknownVersion(2)));
    assert_eq!(SignedForm::parse(&format_3), Err(EnvelopeError::UnknownFormat(3)));
    assert_eq!(SignedForm::parse(&[0xff]), Err(EnvelopeError::UnknownVersion(0xff)));
}

#[test]
fn a_header_must_name_its_signers_exactly() {
    let mut extra = v1_wire(&[OWNER]);
    extra.push(0);

    assert_eq!(SignedForm::parse(&v1_wire(&[])), Err(EnvelopeError::NoSigners));
    assert_eq!(SignedForm::parse(&extra), Err(EnvelopeError::WrongWireLength));
    assert_eq!(SignedForm::parse(&[0, 1]), Err(EnvelopeError::WrongWireLength));
    assert_eq!(SignedForm::parse(&v1_wire(&[OWNER, OWNER])), Err(EnvelopeError::UnsortedSigners));
    assert_eq!(SignedForm::parse(&v1_wire(&[OTHER, OWNER])), Err(EnvelopeError::UnsortedSigners));
    assert!(SignedForm::parse(&v0_wire(&DOMAIN, MessageFormat::LimitedUtf8, &[OTHER, OWNER, OWNER])).is_ok());
}

/// Format 0 holds printable ASCII and line feeds, as the Ledger app checks it, and formats 0 and 1
/// hold at most 1232 bytes in all.
#[test]
fn the_text_must_fit_the_format() {
    let wires = [MessageFormat::RestrictedAscii, MessageFormat::LimitedUtf8, MessageFormat::ExtendedUtf8]
        .map(|format| v0_wire(&DOMAIN, format, &[OWNER]));
    let [ascii, limited, extended] = wires.each_ref().map(|wire| SignedForm::parse(wire).unwrap());
    let fits = |form: &SignedForm<'_>, text: &str| form.preamble(&OWNER, &[text.as_bytes()]).is_ok();
    let longest = "a".repeat(LIMITED_MESSAGE_MAX - 85);
    let longer = "a".repeat(LIMITED_MESSAGE_MAX - 84);

    assert!(fits(&ascii, "send 1 USDC"));
    assert!(fits(&ascii, TEXT));
    for refused in ["tab\there", "carriage\rreturn", "nul\0byte", "delete\u{7f}", "caf\u{e9}"] {
        assert!(!fits(&ascii, refused), "{refused:?}");
    }
    assert!(fits(&limited, "caf\u{e9}\n"));
    assert!(fits(&limited, &longest));
    assert!(!fits(&limited, &longer));
    assert!(fits(&extended, &longer));
    assert_eq!(ascii.preamble(&OWNER, &[b"\xc3"]), Err(EnvelopeError::NotInFormat(MessageFormat::RestrictedAscii)));
    assert_eq!(limited.preamble(&OWNER, &[b"\xc3"]), Err(EnvelopeError::NotInFormat(MessageFormat::LimitedUtf8)));
    assert_eq!(limited.preamble(&OWNER, &[]), Err(EnvelopeError::EmptyText));
}

#[test]
fn bytes_that_are_neither_form_are_refused() {
    assert_eq!(SignedForm::of_signed(b"another text", TEXT, &OWNER), Err(EnvelopeError::NotAnEnvelope));
    assert_eq!(SignedForm::of_signed(&SIGNING_DOMAIN, TEXT, &OWNER), Err(EnvelopeError::WrongWireLength));
}

#[test]
fn a_hardware_wallet_shows_ascii_and_line_feeds() {
    assert!(hardware_wallet_shows(TEXT));
    assert!(!hardware_wallet_shows("send 1 caf\u{e9}"));
    assert!(!hardware_wallet_shows("tab\there"));
}

fn arbitrary_wire() -> impl Strategy<Value = Vec<u8>> {
    let signers = proptest::collection::vec(proptest::array::uniform32(any::<u8>()), 1..4);
    let v0 =
        (proptest::array::uniform32(any::<u8>()), 0u8..3, signers.clone()).prop_map(|(domain, format, signers)| {
            v0_wire(&domain, MessageFormat::try_from(format).unwrap_or(MessageFormat::LimitedUtf8), &signers)
        });
    let v1 = signers.prop_map(|mut signers| {
        signers.sort();
        signers.dedup();
        v1_wire(&signers)
    });

    prop_oneof![v0, v1]
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..200), text in ".{0,40}") {
        let _ = SignedForm::parse(&bytes);
        let _ = SignedForm::of_signed(&bytes, &text, &OWNER);
        let prefixed = [&SIGNING_DOMAIN[..], &bytes].concat();
        let _ = SignedForm::of_signed(&prefixed, &text, &OWNER);
    }

    #[test]
    fn a_valid_envelope_round_trips(wire in arbitrary_wire(), text in "[ -~\n]{1,80}") {
        let form = SignedForm::parse(&wire).unwrap();
        let owner = match form {
            SignedForm::OffchainV0(header) => header.signers().keys()[0],
            SignedForm::OffchainV1(header) => header.signers().keys()[0],
            SignedForm::Text => OWNER,
        };
        let Ok(preamble) = form.preamble(&owner, &[text.as_bytes()]) else { return Ok(()) };
        let message = preamble.message(&[text.as_bytes()]);

        prop_assert_eq!(SignedForm::of_signed(&message, &text, &owner), Ok(form));
        prop_assert_eq!(form.wire(), wire.as_slice());
        prop_assert_eq!(vec![SignedForm::parse(form.wire())], vec![Ok(form)]);
    }
}
