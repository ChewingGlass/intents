//! Verifies private statements with the seeded local test keys.

use super::{little_endian, text_commitment, ProofError, SMALL_TEXT};

#[cfg(feature = "test-verifiers")]
const _: () = assert!(
    matches!(option_env!("INTENTS_TEST_VERIFIERS"), Some(value) if matches!(value.as_bytes(), b"1")),
    "The seeded test verifiers require INTENTS_TEST_VERIFIERS=1 for local testing"
);

const _: () = assert!(
    matches!(bunker_register_verifier::SETUP.as_bytes(), b"seeded")
        && matches!(bunker_spend_small_verifier::SETUP.as_bytes(), b"seeded")
        && matches!(bunker_spend_large_verifier::SETUP.as_bytes(), b"seeded")
);

/// What a private spend's proof is for. Each hash is big-endian, as the pool and `sol_poseidon`
/// write it. `recipient_owner_hash` is the owner hash of a transfer's recipient ([`owner_hash`]),
/// or zero when the text names no transfer.
pub struct SpendStatement<'a> {
    pub text: &'a [u8],
    pub private_tx_hash: &'a [u8; 32],
    pub users_root: &'a [u8; 32],
    pub identity: &'a [u8; 32],
    pub recovery_hash: &'a [u8; 32],
    pub recipient_owner_hash: &'a [u8; 32],
}

/// Verifies that a registered owner signed `statement.text`, and owns every note of the spend.
pub fn verify_spend(statement: &SpendStatement<'_>, proof: &[u8; 256]) -> Result<(), ProofError> {
    let text_commitment = text_commitment(statement.text)?;
    let fields = [
        text_commitment,
        little_endian(statement.private_tx_hash),
        little_endian(statement.users_root),
        little_endian(statement.identity),
        little_endian(statement.recovery_hash),
        little_endian(statement.recipient_owner_hash),
    ];

    let holds = match statement.text.len() <= SMALL_TEXT {
        true => bunker_spend_small_verifier::verify(&bunker_spend_small_verifier::Proof::from_le_bytes(proof), fields),
        false => bunker_spend_large_verifier::verify(&bunker_spend_large_verifier::Proof::from_le_bytes(proof), fields),
    };

    holds.then_some(()).ok_or(ProofError::Refused)
}

/// Verifies that `leaf`, big-endian, holds an owner's key and the nullifier key of its own
/// derivation signature.
pub fn verify_registration(leaf: &[u8; 32], proof: &[u8; 256]) -> Result<(), ProofError> {
    let proof = bunker_register_verifier::Proof::from_le_bytes(proof);

    bunker_register_verifier::verify(&proof, [little_endian(leaf)]).then_some(()).ok_or(ProofError::Refused)
}
