//! Kani harnesses of the owner's signature check, which ends the path from the registry's text to an
//! execute, and of the `OwnerApproved` witness that it returns. The harnesses stub Ed25519 with a
//! model. Run them from `programs` with `cargo kani -p bunker -Z stubbing`.
//!
//! The harness fixes every length, because CBMC unrolls a loop over a symbolic length to the whole
//! unwind bound. It covers the raw text only. With an off-chain envelope, the run does not end
//! within minutes.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::{SignedForm, SIGNING_DOMAIN};
use sdp_intents_owner_schemes::{Ed25519, OwnerKind, OwnerScheme, OwnerSignature};

use crate::owner_signature::{verify_as, verify_owner, OwnerIdentity, OwnerSignatureArgs, SigningOwner};

const MESSAGE_MAX: usize = 96;

const OWNER: Address = Address::new_from_array([7; 32]);

/// The message that the program last passed to ed25519.
static VERIFIED: [AtomicU8; MESSAGE_MAX] = [const { AtomicU8::new(0) }; MESSAGE_MAX];
static VERIFIED_LEN: AtomicUsize = AtomicUsize::new(0);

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
    let owner = OWNER.to_bytes();
    let accepted = verify_owner(OwnerIdentity::Ed25519(&owner), &form, signature, &[&part, &suffix]).is_ok();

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

/// Whether the stubbed Ed25519 check accepted the last signature that it read.
static ACCEPTED: AtomicBool = AtomicBool::new(false);

/// `verify_as` returns an `OwnerApproved` only when the owner's scheme accepted the signature, and
/// only for a signature of the owner's kind. An ML-DSA-44 owner without its key account refuses.
#[kani::proof]
#[kani::stub(brine_ed25519::verify_strict, accepts_or_refuses)]
#[kani::unwind(97)]
fn the_owner_witness_needs_an_accepted_signature() {
    let part: [u8; 2] = kani::any();
    let signature_kind: u8 = kani::any();
    let kind = if kani::any() { OwnerKind::Ed25519 } else { OwnerKind::MlDsa44 };
    let owner = SigningOwner { address: &OWNER, kind };
    let signature = OwnerSignatureArgs { kind: signature_kind, bytes: &[0; Ed25519::SIGNATURE_LEN] };

    let approved = verify_as(&owner, None, &SignedForm::Text, &signature, &[&part]).is_ok();

    kani::cover!(approved, "the owner's signature is approved");
    assert!(!approved || (ACCEPTED.load(Ordering::Relaxed) && signature_kind == kind.get()));
    assert!(!approved || kind == OwnerKind::Ed25519);
}

/// Ed25519 as an unknown function: it accepts or refuses any signature, and records which.
fn accepts_or_refuses(
    _owner: &Address,
    _signature: &[u8; 64],
    _pieces: &[&[u8]],
) -> core::result::Result<(), ProgramError> {
    let accepted: bool = kani::any();
    ACCEPTED.store(accepted, Ordering::Relaxed);

    match accepted {
        true => Ok(()),
        false => Err(ProgramError::InvalidArgument),
    }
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
