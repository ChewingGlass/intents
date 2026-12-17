//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_owner_schemes::offchain::SignedForm;
use intents_vector_text::args::Envelope;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::wallet::Identity;

use crate::{Envelopes, SignatureScheme, VerifierProgram};

pub struct OwnerSignature<'a> {
    pub envelope: Envelope<'a>,
    pub signature: &'a [u8],
    pub buffer: Option<SignatureBuffer<'a>>,
}

/// A signature buffer that the request names, and the length of the signature that it must hold.
#[derive(Clone, Copy)]
pub struct SignatureBuffer<'a> {
    view: &'a AccountView,
    len: usize,
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` again, because the intent path calls the registry after it reads
    /// the wallet, and a CPI refuses a writable account that is borrowed.
    pub fn check<P: VerifierProgram>(&self, vector: &AccountView, parts: &[&[u8]]) -> Result<()> {
        let data = vector.try_borrow()?;

        self.check_identity::<P>(&Identity::of_verifier(&data, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?, parts)
    }

    pub fn check_identity<P: VerifierProgram>(&self, identity: &Identity<'_>, parts: &[&[u8]]) -> Result<()> {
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

/// The accounts after the nonce slot, without the signature buffer that `held` names.
pub struct SignatureInputs<'a> {
    pub remaining: &'a [AccountView],
    pub buffer: Option<SignatureBuffer<'a>>,
}

impl<'a> SignatureInputs<'a> {
    pub fn read(held: HeldSignature, accounts: &'a [AccountView]) -> Result<Self> {
        match held {
            HeldSignature::Inline(_) => Ok(Self { remaining: accounts, buffer: None }),
            HeldSignature::Buffer(len) => {
                let (view, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;

                Ok(Self { remaining, buffer: Some(SignatureBuffer { view, len }) })
            }
        }
    }
}
