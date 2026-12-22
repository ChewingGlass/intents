//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_owner_schemes::offchain::SignedForm;
use intents_vector_text::args::Envelope;
use intents_vector_text::wallet::Identity;

use crate::account::{SignatureBuffer, VectorAccount};
use crate::{Envelopes, SignatureScheme, VerifierProgram};

/// The owner's signature, from the data of `Verify` or from the signature buffer that the request names.
pub struct OwnerSignature<'a> {
    pub envelope: Envelope<'a>,
    pub signature: &'a [u8],
    pub buffer: Option<SignatureBuffer<'a>>,
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` only now, so that no borrow of the wallet spans the registry CPI.
    pub fn check<P: VerifierProgram>(&self, vector: &VectorAccount<P>, parts: &[&[u8]]) -> Result<()> {
        let data = vector.data()?;
        let identity = Identity::of_verifier(&data, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;
        let buffered = self.buffer.map(|buffer| buffer.signature()).transpose()?;
        let signature = buffered.as_deref().unwrap_or(self.signature);

        verify_owner::<P::Scheme>(identity.key, identity.added, self.envelope, parts, signature)
    }

    /// The accounts after the nonce slot, without the signature buffer that starts them.
    pub fn accounts_after_buffer<'a>(&self, accounts: &'a [AccountView]) -> Result<&'a [AccountView]> {
        accounts.get(usize::from(self.buffer.is_some())..).ok_or(ProgramError::NotEnoughAccountKeys)
    }
}

/// Refuses a signature that the owner of the identity `identity || .. || added` did not make over
/// `parts` in `envelope`.
pub fn verify_owner<S: SignatureScheme>(
    identity: &[u8],
    added: &[u8],
    envelope: Envelope<'_>,
    parts: &[&[u8]],
    signature: &[u8],
) -> Result<()> {
    const { assert!(matches!(S::ENVELOPES, Envelopes::TextOnly) || S::KEY_LEN == 32) };

    match S::ENVELOPES {
        Envelopes::TextOnly => {
            require!(envelope.bytes().is_empty(), ProgramError::InvalidInstructionData);

            S::verify(S::public_key(identity, added)?, parts, signature)
        }
        Envelopes::OffchainMessage => {
            let key = S::public_key(identity, added)?;
            let signer = identity.try_into().map_err(|_| ProgramError::InvalidAccountData)?;
            let form = SignedForm::parse(envelope.bytes()).map_err(|_| ProgramError::InvalidInstructionData)?;
            let preamble = form.preamble(signer, parts).map_err(|_| ProgramError::InvalidInstructionData)?;
            let message: Vec<&[u8]> = preamble.pieces().into_iter().chain(parts.iter().copied()).collect();

            S::verify(key, &message, signature)
        }
    }
}
