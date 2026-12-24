//! Kani harnesses of the owner's Ed25519 check, which ends the path from the registry's text to a
//! Vector advance. The harnesses stub the Ed25519 scheme with a model. CI runs them with
//! `cargo kani -p text-ed25519 -Z stubbing` from `programs`.
//!
//! The harnesses fix every length, because CBMC unrolls a loop over a symbolic length to the whole
//! unwind bound. They cover the raw text only, as the bunker harnesses did.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use intents_owner_schemes::offchain::SignedForm;
use intents_owner_schemes::{ed25519, SchemeError};
use intents_vector_text::wallet::Identity;

use super::Ed25519Text;
use text_verifier::verify_owner;

const MESSAGE_MAX: usize = 8;

const OWNER: [u8; 32] = [7; 32];

/// The message that the verifier last passed to Ed25519.
static VERIFIED: [AtomicU8; MESSAGE_MAX] = [const { AtomicU8::new(0) }; MESSAGE_MAX];
static VERIFIED_LEN: AtomicUsize = AtomicUsize::new(0);

/// The verifier accepts a signature only over the part and the suffix, with nothing before them.
#[kani::proof]
#[kani::stub(ed25519::verify, records_the_message)]
#[kani::unwind(33)]
fn signature_accepts_only_the_raw_text() {
    let part: [u8; 2] = kani::any();
    let suffix: [u8; 1] = kani::any();

    let signature = [0; ed25519::SIGNATURE_LEN];
    let identity = Identity { key: &OWNER, added: &[] };
    let accepted = verify_owner::<Ed25519Text>(identity, SignedForm::Text, [&part, &suffix], &signature).is_ok();

    let recorded = VERIFIED.each_ref().map(|cell| cell.load(Ordering::Relaxed));
    let is_expected = recorded.get(..VERIFIED_LEN.load(Ordering::Relaxed)).and_then(|rest| rest.strip_prefix(&part))
        == Some(&suffix[..]);

    kani::cover!(accepted, "the verifier accepts a signature");
    assert!(!accepted || is_expected);
}

/// Whether the stubbed Ed25519 check accepted the last signature that it read.
static ACCEPTED: AtomicBool = AtomicBool::new(false);

/// `verify_owner` succeeds only when the Ed25519 scheme accepted the signature, and only for a 32-byte
/// key with no added bytes.
#[kani::proof]
#[kani::stub(ed25519::verify, accepts_or_refuses)]
#[kani::unwind(33)]
fn the_owner_check_needs_an_accepted_signature() {
    let part: [u8; 2] = kani::any();
    let key: [u8; 33] = kani::any();
    let added: [u8; 1] = kani::any();
    let key_len: usize = kani::any();
    let added_len: usize = kani::any();
    kani::assume(key_len <= key.len() && added_len <= added.len());
    let (key, _) = key.split_at(key_len);
    let (added, _) = added.split_at(added_len);

    let signature = [0; ed25519::SIGNATURE_LEN];
    let approved =
        verify_owner::<Ed25519Text>(Identity { key, added }, SignedForm::Text, [&part, &[]], &signature).is_ok();

    kani::cover!(approved, "the owner's signature is approved");
    assert!(!approved || ACCEPTED.load(Ordering::Relaxed));
    assert!(!approved || (key_len == 32 && added_len == 0));
}

/// Ed25519 as an unknown function: it accepts or refuses any signature, and records which.
fn accepts_or_refuses(_identity: &[u8; 32], _message: &[&[u8]], _signature: &[u8]) -> Result<(), SchemeError> {
    let accepted: bool = kani::any();
    ACCEPTED.store(accepted, Ordering::Relaxed);

    match accepted {
        true => Ok(()),
        false => Err(SchemeError::WrongSignature),
    }
}

/// Ed25519 as an unforgeable scheme: it may accept any message, and a message that it accepts is
/// one that `OWNER` signed. It records the message for the harness.
fn records_the_message(identity: &[u8; 32], message: &[&[u8]], _signature: &[u8]) -> Result<(), SchemeError> {
    let length: usize = message.iter().map(|piece| piece.len()).sum();
    kani::assert(*identity == OWNER, "the verifier checks the owner's key");
    kani::assert(length <= MESSAGE_MAX, "the message fits the record");

    VERIFIED_LEN.store(length, Ordering::Relaxed);
    let mut cells = VERIFIED.iter();
    for piece in message {
        for byte in *piece {
            cells.next().inspect(|cell| cell.store(*byte, Ordering::Relaxed));
        }
    }

    match kani::any() {
        true => Ok(()),
        false => Err(SchemeError::WrongSignature),
    }
}
