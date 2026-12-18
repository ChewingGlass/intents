//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_owner_schemes::offchain::SignedForm;
use intents_vector_text::args::Envelope;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::wallet::Identity;

use crate::{Envelopes, SignatureScheme, VerifierProgram};

/// The owner's signature as the data of `Verify` holds it, before the accounts name a buffer.
pub struct SignedRequest<'a> {
    pub envelope: Envelope<'a>,
    pub signature: &'a [u8],
    pub held: HeldSignature,
}

pub struct OwnerSignature<'a> {
    envelope: Envelope<'a>,
    signature: &'a [u8],
    buffer: Option<SignatureBuffer<'a>>,
}

/// A signature buffer that the request names, and the length of the signature that it must hold.
#[derive(Clone, Copy)]
pub struct SignatureBuffer<'a> {
    view: &'a AccountView,
    len: usize,
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` only now, so that no borrow of the wallet spans the registry CPI.
    pub fn check<P: VerifierProgram>(&self, vector: &AccountView, parts: &[&[u8]]) -> Result<()> {
        let data = vector.try_borrow()?;
        let identity = Identity::of_verifier(&data, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;
        let Some(buffer) = self.buffer else {
            return verify_owner::<P::Scheme>(identity.key, identity.added, self.envelope, parts, self.signature);
        };

        require!(
            buffer.view.owned_by(&P::ID) && buffer.view.data_len() == buffer.len,
            ProgramError::InvalidAccountData
        );

        verify_owner::<P::Scheme>(identity.key, identity.added, self.envelope, parts, &buffer.view.try_borrow()?)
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

/// The owner's signature, and the accounts after the nonce slot without the signature buffer.
pub struct SignatureInputs<'a> {
    pub owner: OwnerSignature<'a>,
    pub remaining: &'a [AccountView],
}

impl<'a> SignedRequest<'a> {
    /// Takes the signature buffer that `held` names from the start of `accounts`.
    pub fn read_buffer(self, accounts: &'a [AccountView]) -> Result<SignatureInputs<'a>> {
        let (buffer, remaining) = match self.held {
            HeldSignature::Inline(_) => (None, accounts),
            HeldSignature::Buffer(len) => {
                let (view, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;

                (Some(SignatureBuffer { view, len }), remaining)
            }
        };
        let Self { envelope, signature, .. } = self;

        Ok(SignatureInputs { owner: OwnerSignature { envelope, signature, buffer }, remaining })
    }
}
