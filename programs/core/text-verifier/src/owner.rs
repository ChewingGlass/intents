//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use anchor_lang::prelude::*;
use intents_vector_text::args::Envelope;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::wallet::Identity;

use crate::{SignatureScheme, VerifierProgram};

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
            return P::Scheme::verify(identity.key, identity.added, self.envelope, parts, self.signature);
        };

        require!(
            buffer.view.owned_by(&P::ID) && buffer.view.data_len() == buffer.len,
            ProgramError::InvalidAccountData
        );

        P::Scheme::verify(identity.key, identity.added, self.envelope, parts, &buffer.view.try_borrow()?)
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
