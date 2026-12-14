use pinocchio::{cpi::set_return_data, error::ProgramError, ProgramResult};
use sdp_intents_owner_schemes::ml_dsa_44::message_mu;
use sdp_intents_spec::vector_identity::VECTOR_IDENTITY_TAIL_LEN;
use solana_ml_dsa::ml_dsa_44::{PreparedPoly, PreparedVerifyingKey, Signature, VerifyingKey};

use crate::error::VectorTextError;
use crate::{SignatureLocation, TextScheme};

type PreparedKey = PreparedVerifyingKey<false>;
const POLY_BYTES: usize = core::mem::size_of::<PreparedPoly>();
pub const PREPARED_KEY_PADDING: [u8; 2] = [0; 2];
const _: () = assert!(POLY_BYTES == vector_interface::EXPAND_LEN);
const _: () = assert!((vector_interface::IDENTITY
    + TextMlDsa44::KEY_LEN
    + VECTOR_IDENTITY_TAIL_LEN
    + PREPARED_KEY_PADDING.len())
.is_multiple_of(core::mem::align_of::<PreparedKey>()));

pub struct TextMlDsa44;

impl TextScheme for TextMlDsa44 {
    const KEY_LEN: usize = VerifyingKey::<false>::BYTE_LEN;
    const SIGNATURE: SignatureLocation = SignatureLocation::Buffer(Signature::BYTE_LEN);

    fn expand(key: &[u8], added: &[u8]) -> ProgramResult {
        let key = VerifyingKey::<false>::ref_from_bytes(key).map_err(|_| ProgramError::InvalidAccountData)?;
        if added.is_empty() {
            set_return_data(&PREPARED_KEY_PADDING);

            return Ok(());
        }

        let added = added.strip_prefix(&PREPARED_KEY_PADDING).ok_or(ProgramError::InvalidAccountData)?;
        match added.len() {
            PreparedKey::BYTE_LEN => Ok(()),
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

    fn verify(_key: &[u8], added: &[u8], envelope: &[u8], parts: &[&[u8]], signature: &[u8]) -> ProgramResult {
        if !envelope.is_empty() {
            return Err(ProgramError::InvalidInstructionData);
        }

        let added = added.strip_prefix(&PREPARED_KEY_PADDING).ok_or(ProgramError::InvalidAccountData)?;
        let prepared = PreparedKey::ref_from_bytes(added).map_err(|_| ProgramError::InvalidAccountData)?;
        let signature = Signature::ref_from_bytes(signature).map_err(|_| ProgramError::InvalidInstructionData)?;
        let mu = message_mu(prepared.public_key_hash(), parts);

        prepared.verify_mu(&mu, signature).map_err(|_| VectorTextError::WrongSignature.into())
    }
}
