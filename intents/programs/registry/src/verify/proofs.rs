//! Kani harnesses for the two comparisons that end the registry's render-and-compare path. Each
//! harness stubs the cryptography with a model and bounds the lengths of its inputs. Run them from
//! `intents/programs` with `cargo kani -p registry -Z stubbing`.
//!
//! The signature harness fixes every length, because CBMC unrolls a loop over a symbolic length to
//! the whole unwind bound. It covers the raw text only. With an off-chain envelope, the run does not
//! end within minutes.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::{SignedForm, SIGNING_DOMAIN};
use sdp_intents_owner_schemes::{Ed25519, OwnerScheme, OwnerSignature};

use super::check::verify_signed;
use super::program_recipe::Hashed;

const SECTION_MAX: usize = 8;
const MESSAGE_MAX: usize = 96;

const OWNER: Address = Address::new_from_array([7; 32]);

/// The message that the program last passed to ed25519.
static VERIFIED: [AtomicU8; MESSAGE_MAX] = [const { AtomicU8::new(0) }; MESSAGE_MAX];
static VERIFIED_LEN: AtomicUsize = AtomicUsize::new(0);

#[kani::proof]
#[kani::stub(anchor_lang::sha256, injective_hash)]
#[kani::unwind(33)]
fn stored_check_accepts_only_the_expected_section() {
    let expected: [u8; SECTION_MAX] = kani::any();
    let actual: [u8; SECTION_MAX] = kani::any();
    let (expected, actual) = (any_prefix(&expected), any_prefix(&actual));

    let hashed = Hashed {
        num_instructions: 1,
        instructions_hash: injective_hash(expected),
        signers: Vec::new(),
        outputs: Vec::new(),
    };

    assert_eq!(hashed.check_section(actual).is_ok(), actual == expected);
}

#[kani::proof]
#[kani::stub(brine_ed25519::verify_strict, records_the_message)]
#[kani::unwind(97)]
fn signature_accepts_only_the_raw_text() {
    accepts_only_the_text_or_its_envelope(&[]);
}

/// The program accepts a signature only over the part and the suffix, or over them in the
/// off-chain message that `envelope` heads.
fn accepts_only_the_text_or_its_envelope(envelope: &[u8]) {
    let part: [u8; 2] = kani::any();
    let suffix: [u8; 1] = kani::any();

    let Ok(form) = SignedForm::parse(envelope) else {
        return;
    };

    let signature = OwnerSignature::new(Ed25519::KIND, &[0; Ed25519::SIGNATURE_LEN]);
    let accepted = verify_signed(&form, &OWNER, signature, &part, &suffix).is_ok();

    let content_len = u16::try_from(part.len() + suffix.len()).unwrap_or(u16::MAX).to_le_bytes();
    let (domain, length): (&[u8], &[u8]) = match envelope.first() {
        None => (&[], &[]),
        Some(0) => (&SIGNING_DOMAIN, &content_len),
        Some(_) => (&SIGNING_DOMAIN, &[]),
    };
    let recorded = VERIFIED.each_ref().map(|cell| cell.load(Ordering::Relaxed));
    let is_expected = recorded
        .get(..VERIFIED_LEN.load(Ordering::Relaxed))
        .and_then(|rest| rest.strip_prefix(domain))
        .and_then(|rest| rest.strip_prefix(envelope))
        .and_then(|rest| rest.strip_prefix(length))
        .and_then(|rest| rest.strip_prefix(&part))
        == Some(&suffix);

    kani::cover!(accepted, "the program accepts a signature");
    assert!(!accepted || is_expected);
}

/// Up to `N` symbolic bytes.
fn any_prefix<const N: usize>(bytes: &[u8; N]) -> &[u8] {
    bytes.split_at(kani::any_where(|len: &usize| *len <= N)).0
}

/// SHA-256 as an injective function: the length, then the bytes. It is injective up to 31 bytes.
fn injective_hash(bytes: &[u8]) -> [u8; 32] {
    kani::assert(bytes.len() < 32, "the input fits the injective model");
    let length = u8::try_from(bytes.len()).unwrap_or(u8::MAX);
    let mut digest = core::iter::once(length).chain(bytes.iter().copied());

    core::array::from_fn(|_| digest.next().unwrap_or(0))
}

/// Ed25519 as an unforgeable scheme: it may accept any message, and a message that it accepts is
/// one that `OWNER` signed. It records the message for the harness.
fn records_the_message(
    owner: &Address,
    _signature: &[u8; 64],
    pieces: &[&[u8]],
) -> core::result::Result<(), ProgramError> {
    let length: usize = pieces.iter().map(|piece| piece.len()).sum();
    kani::assert(*owner == OWNER, "the program verifies the owner's key");
    kani::assert(length <= MESSAGE_MAX, "the message fits the record");

    VERIFIED_LEN.store(length, Ordering::Relaxed);
    let mut cells = VERIFIED.iter();
    for piece in pieces {
        for byte in *piece {
            cells.next().inspect(|cell| cell.store(*byte, Ordering::Relaxed));
        }
    }

    match kani::any() {
        true => Ok(()),
        false => Err(ProgramError::InvalidArgument),
    }
}
