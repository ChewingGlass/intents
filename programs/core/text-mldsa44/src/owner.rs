//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use anchor_lang::prelude::*;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::wallet::Identity;

use crate::{deployment, scheme};

pub struct OwnerSignature<'a> {
    pub envelope: &'a [u8],
    pub signature: &'a [u8],
    pub buffer: Option<&'a AccountView>,
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` again, because the intent path calls the registry after it reads
    /// the wallet, and a CPI refuses a writable account that is borrowed.
    pub fn check(&self, vector: &AccountView, parts: &[&[u8]]) -> Result<()> {
        let data = vector.try_borrow()?;

        self.check_identity(&Identity::of_verifier(&data, &deployment(), scheme::KEY_LEN)?, parts)
    }

    pub fn check_identity(&self, identity: &Identity<'_>, parts: &[&[u8]]) -> Result<()> {
        let Some(buffer) = self.buffer else {
            return scheme::verify(identity.key, identity.added, self.envelope, parts, self.signature);
        };

        require!(
            buffer.owned_by(&crate::ID) && buffer.data_len() == scheme::SIGNATURE_LEN,
            ProgramError::InvalidAccountData
        );

        scheme::verify(identity.key, identity.added, self.envelope, parts, &buffer.try_borrow()?)
    }
}

/// The accounts after the nonce slot, without the signature buffer that `held` names.
pub struct SignatureInputs<'a> {
    pub remaining: &'a [AccountView],
    pub buffer: Option<&'a AccountView>,
}

impl<'a> SignatureInputs<'a> {
    pub fn read(held: HeldSignature, accounts: &'a [AccountView]) -> Result<Self> {
        match held {
            HeldSignature::Inline(_) => Ok(Self { remaining: accounts, buffer: None }),
            HeldSignature::Buffer(_) => {
                let (buffer, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;

                Ok(Self { remaining, buffer: Some(buffer) })
            }
        }
    }
}
