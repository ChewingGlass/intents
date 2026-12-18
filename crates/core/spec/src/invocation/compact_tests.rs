use alloc::format;
use alloc::vec::Vec;
use bytemuck::from_bytes;
use core::mem::offset_of;
use proptest::prelude::*;

use super::{compact_passed_span, Invocation, VersionIds};
use crate::{Address, IntentDoc, SpecError};

const INTERFACE: [u8; 70] = [11; 70];
const IMPLEMENTATION: [u8; 70] = [12; 70];
const DISCRIMINATOR: [u8; 8] = [4; 8];

fn check(input: &[u8], rest: &[u8]) -> Vec<u8> {
    let length = u16::try_from(input.len()).unwrap().to_le_bytes();
    let tail = [&[0, 160, 0, 1][..], &[0; 8], &[0, 0], &length, input].concat();
    let intent_len = offset_of!(IntentDoc, flags).checked_add(tail.len()).unwrap();
    let [a, b] = u16::try_from(intent_len.checked_sub(8).unwrap()).unwrap().to_le_bytes();
    let header = [b'I', b'N', b'T', b'N', 1, 3, a, b];
    let intent = [&header[..], &INTERFACE, &IMPLEMENTATION, &tail].concat();

    [&DISCRIMINATOR[..], &u32::try_from(intent.len()).unwrap().to_le_bytes(), &intent, rest].concat()
}

/// A check whose args end in a span of `instructions`, after `input` and 31 zero bytes of other args.
fn spanned(input: &[u8], instructions: &[u8]) -> Vec<u8> {
    let len = u32::try_from(instructions.len()).unwrap().to_le_bytes();
    let rest = [&[0; 31][..], &len, instructions, &[0; 5]].concat();

    check(input, &rest)
}

/// The check that the compact form of `original` expands to.
fn expanded(original: &[u8], accounts: &[Address], instructions: &[u8]) -> Vec<u8> {
    let encoded = compact_passed_span(original, accounts).unwrap();
    let invocation = Invocation::decode(&encoded, accounts).unwrap();
    let ids = VersionIds { interface: from_bytes(&INTERFACE), implementation: from_bytes(&IMPLEMENTATION) };

    invocation.passed_span().unwrap().expand(ids, &DISCRIMINATOR, instructions).unwrap()
}

const INSTRUCTIONS: [u8; 29] =
    [2, 0, 3, 2, 0, 1, 3, 2, 0, 3, 1, 0x7d, 0xaa, 4, 6, 0, 0, 1, 2, 2, 3, 3, 0, 4, 0, 5, 0, 6, 3];

#[test]
fn public_keys_use_account_references_and_the_portable_ids_are_omitted() {
    let accounts = [Address([7; 32]), Address([8; 32])];
    let input = [&accounts[0].0[..], &accounts[1].0, &accounts[0].0].concat();
    let original = spanned(&input, &INSTRUCTIONS);
    let encoded = compact_passed_span(&original, &accounts).unwrap();

    assert_eq!(expanded(&original, &accounts, &INSTRUCTIONS), original);
    assert!(encoded.len() < 120);
    assert!(!encoded.windows(32).any(|bytes| bytes == accounts[0].0));
}

#[test]
fn bad_references_and_lengths_fail_closed() {
    assert_eq!(Invocation::decode(&[1, 32, 0, 128], &[]).err(), Some(SpecError::BadIndex));
    assert_eq!(Invocation::decode(&[1, 0, 128], &[]).err(), Some(SpecError::TooLarge));
    assert_eq!(Invocation::decode(&[2, 0, 0], &[]).err(), Some(SpecError::UnsupportedVersion));
    assert_eq!(Invocation::decode(&[1, 0, 0, 0, 9], &[]).err(), Some(SpecError::LengthMismatch));
}

#[test]
fn references_above_126_round_trip() {
    let accounts = (0..=255u8).map(|byte| Address([byte; 32])).collect::<Vec<_>>();
    let original = spanned(&[200; 32], &INSTRUCTIONS);

    assert_eq!(expanded(&original, &accounts, &INSTRUCTIONS), original);
}

#[test]
fn a_passed_span_replaces_its_calls_with_writable_bits() {
    let instructions = INSTRUCTIONS;
    let original = spanned(&[7; 32], &instructions);
    let accounts = [Address([7; 32])];
    let encoded = compact_passed_span(&original, &accounts).unwrap();
    let invocation = Invocation::decode(&encoded, &accounts).unwrap();
    let span = invocation.passed_span().unwrap();
    let ids = VersionIds { interface: from_bytes(&INTERFACE), implementation: from_bytes(&IMPLEMENTATION) };

    assert_eq!(span.writes(), &[0b0001_0101, 1]);
    assert!(!encoded.windows(2).any(|bytes| bytes == [0x7d, 0xaa]));
    assert_eq!(span.expand(ids, &DISCRIMINATOR, &instructions).unwrap(), original);
}

proptest! {
    #[test]
    fn valid_invocations_round_trip(input in prop::collection::vec(any::<u8>(), 0..2048)) {
        let accounts = [Address([0; 32]), Address([255; 32])];
        let original = spanned(&input, &INSTRUCTIONS);

        prop_assert_eq!(expanded(&original, &accounts, &INSTRUCTIONS), original);
    }

    #[test]
    fn arbitrary_invocations_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
        if let Ok(invocation) = Invocation::decode(&bytes, &[Address([0; 32])]) {
            let ids = VersionIds { interface: from_bytes(&INTERFACE), implementation: from_bytes(&IMPLEMENTATION) };
            let _ = invocation.passed_span().map(|span| span.expand(ids, &DISCRIMINATOR, &[]));
        }
    }
}
