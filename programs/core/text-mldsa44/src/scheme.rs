//! The ML-DSA-44 scheme: an owner signs the raw text. `Expand` prepares the key in the identity, one
//! polynomial at a time, so that `Verify` reads a prepared key in place.

use anchor_lang::prelude::*;
use intents_owner_schemes::ml_dsa_44::message_mu;
use intents_spec::registry::vector_identity::VECTOR_IDENTITY_TAIL_LEN;
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::vector::IDENTITY_OFFSET;
use intents_vector_text::VectorTextError;
use pinocchio::cpi::{set_return_data, MAX_RETURN_DATA};
use solana_ml_dsa::ml_dsa_44::{PreparedPoly, PreparedVerifyingKey, Signature, VerifyingKey};

use text_verifier::{Envelopes, SignatureScheme};

type PreparedKey = PreparedVerifyingKey<false>;
const POLY_BYTES: usize = core::mem::size_of::<PreparedPoly>();
pub const KEY_LEN: usize = VerifyingKey::<false>::BYTE_LEN;
pub const SIGNATURE_LEN: usize = Signature::BYTE_LEN;
/// The first return of `Expand` aligns the prepared key in the account.
pub const PREPARED_KEY_PADDING: [u8; 1] = [0; 1];

const _: () = assert!(POLY_BYTES == MAX_RETURN_DATA);
const _: () = assert!((IDENTITY_OFFSET + KEY_LEN + VECTOR_IDENTITY_TAIL_LEN + PREPARED_KEY_PADDING.len())
    .is_multiple_of(core::mem::align_of::<PreparedKey>()));

pub struct MlDsa44Text;

impl SignatureScheme for MlDsa44Text {
    const KEY_LEN: usize = KEY_LEN;
    const SIGNATURE: SignatureLocation = SignatureLocation::InlineOrBuffer(SIGNATURE_LEN);
    const ENVELOPES: Envelopes = Envelopes::TextOnly;

    type PublicKey = PreparedKey;

    /// The prepared key that `Expand` added after the padding.
    fn public_key<'a>(_identity: &'a [u8], added: &'a [u8]) -> Result<&'a PreparedKey> {
        let added = added.strip_prefix(&PREPARED_KEY_PADDING).ok_or(ProgramError::InvalidAccountData)?;

        PreparedKey::ref_from_bytes(added).map_err(|_| ProgramError::InvalidAccountData)
    }

    fn verify(key: &PreparedKey, message: &[&[u8]], signature: &[u8]) -> Result<()> {
        let signature = Signature::ref_from_bytes(signature).map_err(|_| ProgramError::InvalidInstructionData)?;
        let mu = message_mu(key.public_key_hash(), message);

        key.verify_mu(&mu, signature).map_err(|_| VectorTextError::WrongSignature.into())
    }

    /// Returns the next piece of the prepared key after `added`: the padding, each polynomial, then the
    /// hash of the public key. A complete identity returns nothing.
    fn expand(identity: &[u8], added: &[u8]) -> Result<()> {
        let key = VerifyingKey::<false>::ref_from_bytes(identity).map_err(|_| ProgramError::InvalidAccountData)?;
        if added.is_empty() {
            set_return_data(&PREPARED_KEY_PADDING);

            return Ok(());
        }

        let prepared = added.strip_prefix(&PREPARED_KEY_PADDING).ok_or(ProgramError::InvalidAccountData)?;
        match prepared.len() {
            PreparedKey::BYTE_LEN => Self::public_key(identity, added).map(|_| ()),
            PreparedKey::PUBLIC_KEY_HASH_OFFSET => {
                set_return_data(&key.public_key_hash());

                Ok(())
            }
            len if len < PreparedKey::PUBLIC_KEY_HASH_OFFSET && len.is_multiple_of(POLY_BYTES) => {
                let index = len.checked_div(POLY_BYTES).ok_or(ProgramError::InvalidAccountData)?;
                let mut poly = PreparedPoly::ZERO;
                key.prepare_poly_into(index, &mut poly).map_err(|_| ProgramError::InvalidAccountData)?;
                set_return_data(poly.as_bytes());

                Ok(())
            }
            _ => Err(ProgramError::InvalidAccountData),
        }
    }
}
