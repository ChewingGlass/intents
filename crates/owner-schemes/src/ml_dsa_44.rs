//! ML-DSA-44 owners: FIPS 204 with SHAKE and an empty context. The 1,312-byte key does not fit in
//! `BunkerV1.owner`, so a key account holds the key and its prepared form, and `BunkerV1.owner`
//! holds the SHA-256 of the key. The identity is the prepared key, read in place.
//!
//! `solana-ml-dsa` checks only the layout of a prepared key. A prepared key is valid only when the
//! reader's own code prepared it from the key, so only [`MlDsa44::prepare`] writes one.

use alloc::vec;
use alloc::vec::Vec;

use solana_ml_dsa::ml_dsa_44::{PreparedVerifyingKey, Signature, VerifyingKey};
use solana_shake::Shake256;

use crate::{OwnerScheme, SchemeError, StoredKeyScheme};

pub struct MlDsa44;

/// The prepared form of an ML-DSA-44 key for SHAKE, not TurboSHAKE.
pub type PreparedKey = PreparedVerifyingKey<false>;

/// The bytes before the message in FIPS 204 `M′ = 0 ‖ |ctx| ‖ ctx ‖ M`, for an empty context.
const EMPTY_CONTEXT: [u8; 2] = [0, 0];
const ROW_LEN: usize = PreparedKey::ROW_BYTE_LEN;
const ROWS: usize = 4;
const PREPARED_WORDS: usize = 5_136;

const _: () = {
    assert!(MlDsa44::PUBLIC_KEY_LEN == VerifyingKey::<false>::BYTE_LEN);
    assert!(MlDsa44::SIGNATURE_LEN == Signature::BYTE_LEN);
    assert!(MlDsa44::PREPARED_LEN == 20_544);
    assert!(PreparedKey::PUBLIC_KEY_HASH_OFFSET == ROWS * ROW_LEN);
    assert!(PREPARED_WORDS * 4 == MlDsa44::PREPARED_LEN);
};

impl OwnerScheme for MlDsa44 {
    const KIND: u8 = 1;
    const SIGNATURE_LEN: usize = 2_420;
    type Identity = PreparedKey;

    /// The parts go into the sponge one after another, so a message in parts costs no copy.
    fn verify(identity: &PreparedKey, message: &[&[u8]], signature: &[u8]) -> Result<(), SchemeError> {
        let signature = Signature::ref_from_bytes(signature).map_err(|_| SchemeError::WrongSignature)?;
        let mut sponge = Shake256::new();
        sponge.absorb(identity.public_key_hash());
        sponge.absorb(&EMPTY_CONTEXT);
        message.iter().for_each(|part| sponge.absorb(part));
        let mut mu = [0; 64];
        sponge.finalize().squeeze(&mut mu);

        identity.verify_mu(&mu, signature).map_err(|_| SchemeError::WrongSignature)
    }
}

impl StoredKeyScheme for MlDsa44 {
    const PUBLIC_KEY_LEN: usize = 1_312;
    const PREPARED_LEN: usize = PreparedKey::BYTE_LEN;
    const PREPARED_ALIGN: usize = 4;

    /// The prepared key is four rows of 5,120 bytes, then the 64-byte hash of the key. A call
    /// prepares each row that it holds and the last call did not, and the call that holds the
    /// whole form writes the hash.
    fn prepare(public_key: &[u8], prepared: &mut [u8], previous_len: usize) -> Result<(), SchemeError> {
        let key = VerifyingKey::<false>::ref_from_bytes(public_key).map_err(|_| SchemeError::WrongKey)?;
        if previous_len > prepared.len() || prepared.len() > Self::PREPARED_LEN {
            return Err(SchemeError::WrongKey);
        }

        let rows_before = previous_len.checked_div(ROW_LEN).ok_or(SchemeError::WrongKey)?;
        let complete = prepared.len() == Self::PREPARED_LEN;
        let (rows, _) = prepared.as_chunks_mut::<ROW_LEN>();
        for (index, row) in rows.iter_mut().enumerate().take(ROWS).skip(rows_before) {
            let row = PreparedKey::borrow_row_mut(row).map_err(|_| SchemeError::WrongKey)?;
            key.prepare_row_into(index, row).map_err(|_| SchemeError::WrongKey)?;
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

/// A prepared key in memory, for a reader that has the key and not its key account. It prepares
/// with [`MlDsa44::prepare`], so it holds the bytes that a key account holds.
pub struct PreparedKeyBuf(Vec<u32>);

impl PreparedKeyBuf {
    pub fn prepare(public_key: &[u8]) -> Result<Self, SchemeError> {
        let mut words = vec![0; PREPARED_WORDS];
        MlDsa44::prepare(public_key, bytemuck::cast_slice_mut(&mut words), 0)?;

        Ok(Self(words))
    }

    pub fn identity(&self) -> Result<&PreparedKey, SchemeError> {
        MlDsa44::identity(bytemuck::cast_slice(&self.0))
    }
}

#[cfg(test)]
mod tests;
