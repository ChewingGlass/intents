//! ML-DSA-44 owners: FIPS 204 with SHAKE and an empty context. The 1,312-byte key is too large to be
//! the identity, so an account holds the key and its prepared form. The identity is the prepared key,
//! read in place.
//!
//! `solana-ml-dsa` checks only the layout of a prepared key. A prepared key is valid only when the
//! reader's own code prepared it from the key, so only [`MlDsa44::prepare`] writes one.

use solana_ml_dsa::ml_dsa_44::PreparedVerifyingKey;
pub use solana_ml_dsa::ml_dsa_44::{PreparedPoly, Signature, VerifyingKey};
use solana_shake::Shake256;

use crate::{OwnerScheme, SchemeError, StoredKeyScheme};

pub struct MlDsa44;

/// The prepared form of an ML-DSA-44 key for SHAKE, not TurboSHAKE.
pub type PreparedKey = PreparedVerifyingKey<false>;

/// The bytes before the message in FIPS 204 `M′ = 0 ‖ |ctx| ‖ ctx ‖ M`, for an empty context.
const EMPTY_CONTEXT: [u8; 2] = [0, 0];
const POLY_LEN: usize = core::mem::size_of::<PreparedPoly>();
const POLYS: usize = 20;

const _: () = {
    assert!(MlDsa44::PUBLIC_KEY_LEN == VerifyingKey::<false>::BYTE_LEN);
    assert!(MlDsa44::SIGNATURE_LEN == Signature::BYTE_LEN);
    assert!(MlDsa44::PREPARED_LEN == 20_544);
    assert!(PreparedKey::PUBLIC_KEY_HASH_OFFSET == POLYS * POLY_LEN);
};

impl OwnerScheme for MlDsa44 {
    const KIND: u8 = 1;
    const SIGNATURE_LEN: usize = 2_420;
    type Identity = PreparedKey;

    /// The parts go into the sponge one after another, so a message in parts costs no copy.
    fn verify(identity: &PreparedKey, message: &[&[u8]], signature: &[u8]) -> Result<(), SchemeError> {
        let signature = Signature::ref_from_bytes(signature).map_err(|_| SchemeError::WrongSignature)?;
        let mu = message_mu(identity.public_key_hash(), message);

        identity.verify_mu(&mu, signature).map_err(|_| SchemeError::WrongSignature)
    }
}

/// Verifies a signature with the 1,312-byte key, not its prepared form. A host check that runs once
/// has no use for the prepared form. It has the same result as [`MlDsa44::verify`].
pub fn verify_public_key(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), SchemeError> {
    let key = VerifyingKey::<false>::ref_from_bytes(public_key).map_err(|_| SchemeError::WrongKey)?;
    let signature = Signature::ref_from_bytes(signature).map_err(|_| SchemeError::WrongSignature)?;

    key.verify(message, signature).map_err(|_| SchemeError::WrongSignature)
}

pub fn message_mu(public_key_hash: &[u8; 64], message: &[&[u8]]) -> [u8; 64] {
    let mut sponge = Shake256::new();
    sponge.absorb(public_key_hash);
    sponge.absorb(&EMPTY_CONTEXT);
    message.iter().for_each(|part| sponge.absorb(part));
    let mut mu = [0; 64];
    sponge.finalize().squeeze(&mut mu);

    mu
}

impl StoredKeyScheme for MlDsa44 {
    const PUBLIC_KEY_LEN: usize = 1_312;
    const PREPARED_LEN: usize = PreparedKey::BYTE_LEN;
    const PREPARED_ALIGN: usize = 4;

    /// The prepared key is 20 polynomials of 1,024 bytes, then the 64-byte hash of the key. A call
    /// prepares each polynomial that it holds and the last call did not, and the call that holds
    /// the whole form writes the hash.
    fn prepare(public_key: &[u8], prepared: &mut [u8], previous_len: usize) -> Result<(), SchemeError> {
        let key = VerifyingKey::<false>::ref_from_bytes(public_key).map_err(|_| SchemeError::WrongKey)?;
        if previous_len > prepared.len() || prepared.len() > Self::PREPARED_LEN {
            return Err(SchemeError::WrongKey);
        }

        let polys_before = previous_len.checked_div(POLY_LEN).ok_or(SchemeError::WrongKey)?;
        let complete = prepared.len() == Self::PREPARED_LEN;
        let (polys, _) = prepared.as_chunks_mut::<POLY_LEN>();
        let mut poly = PreparedPoly::ZERO;
        for (index, bytes) in polys.iter_mut().enumerate().take(POLYS).skip(polys_before) {
            key.prepare_poly_into(index, &mut poly).map_err(|_| SchemeError::WrongKey)?;
            bytes.copy_from_slice(poly.as_bytes());
        }

        if complete {
            let hash = prepared.get_mut(PreparedKey::PUBLIC_KEY_HASH_OFFSET..).ok_or(SchemeError::WrongKey)?;
            hash.copy_from_slice(&key.public_key_hash());
        }

        Ok(())
    }

    fn identity(prepared: &[u8]) -> Result<&PreparedKey, SchemeError> {
        PreparedKey::ref_from_bytes(prepared).map_err(|_| SchemeError::WrongKey)
    }
}

#[cfg(test)]
mod tests;
