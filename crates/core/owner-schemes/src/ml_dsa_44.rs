//! ML-DSA-44 owners: FIPS 204 with SHAKE and an empty context. A program verifies with
//! the prepared form of the 1,312-byte key, which it reads in place from the wallet account.
//!
//! `solana-ml-dsa` checks only the layout of a prepared key. A prepared key is valid only when the
//! reader's own code prepared it from the key.

use solana_ml_dsa::ml_dsa_44::PreparedVerifyingKey;
pub use solana_ml_dsa::ml_dsa_44::{PreparedPoly, Signature, VerifyingKey};
use solana_shake::Shake256;

use crate::{SchemeError, SignatureLocation};

/// The prepared form of an ML-DSA-44 key for SHAKE, not TurboSHAKE.
pub type PreparedKey = PreparedVerifyingKey<false>;

pub const KEY_LEN: usize = VerifyingKey::<false>::BYTE_LEN;
pub const SIGNATURE_LEN: usize = Signature::BYTE_LEN;
pub const SIGNATURE: SignatureLocation = SignatureLocation::InlineOrBuffer(SIGNATURE_LEN);
/// The first return of the verifier's `Expand`, which aligns the prepared key in the account.
pub const PREPARED_KEY_PADDING: [u8; 1] = [0; 1];
/// What the verifier's `Expand` adds to the identity: the padding, then the prepared key.
pub const ADDED_LEN: usize = PREPARED_KEY_PADDING.len() + PreparedKey::BYTE_LEN;

/// The bytes before the message in FIPS 204 `M′ = 0 ‖ |ctx| ‖ ctx ‖ M`, for an empty context.
const EMPTY_CONTEXT: [u8; 2] = [0, 0];

/// `message` is the signed message in parts. The parts go into the sponge one after another, so a
/// message in parts costs no copy.
pub fn verify(key: &PreparedKey, message: &[&[u8]], signature: &[u8]) -> Result<(), SchemeError> {
    let signature = Signature::ref_from_bytes(signature).map_err(|_| SchemeError::WrongSignature)?;
    let mu = message_mu(key.public_key_hash(), message);

    key.verify_mu(&mu, signature).map_err(|_| SchemeError::WrongSignature)
}

/// Verifies a signature with the 1,312-byte key, not its prepared form. A host check that runs once
/// has no use for the prepared form. It has the same result as [`verify`].
pub fn verify_public_key(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), SchemeError> {
    let key = VerifyingKey::<false>::ref_from_bytes(public_key).map_err(|_| SchemeError::WrongKey)?;
    let signature = Signature::ref_from_bytes(signature).map_err(|_| SchemeError::WrongSignature)?;

    key.verify(message, signature).map_err(|_| SchemeError::WrongSignature)
}

fn message_mu(public_key_hash: &[u8; 64], message: &[&[u8]]) -> [u8; 64] {
    let mut sponge = Shake256::new();
    sponge.absorb(public_key_hash);
    sponge.absorb(&EMPTY_CONTEXT);
    message.iter().for_each(|part| sponge.absorb(part));
    let mut mu = [0; 64];
    sponge.finalize().squeeze(&mut mu);

    mu
}

#[cfg(test)]
mod tests;
