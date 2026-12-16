//! The owner's signature over the whole text, by the key that the Vector account holds.

use anchor_lang::prelude::*;
use intents_vector_text::wallet::Identity;

use crate::{deployment, scheme};

pub struct OwnerSignature<'a> {
    pub envelope: &'a [u8],
    pub signature: &'a [u8],
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` again, because the intent path calls the registry after it reads
    /// the wallet, and a CPI refuses a writable account that is borrowed.
    pub fn check(&self, vector: &AccountView, parts: &[&[u8]]) -> Result<()> {
        let data = vector.try_borrow()?;

        self.check_identity(&Identity::of_verifier(&data, &deployment(), scheme::KEY_LEN)?, parts)
    }

    pub fn check_identity(&self, identity: &Identity<'_>, parts: &[&[u8]]) -> Result<()> {
        scheme::verify(identity.key, identity.added, self.envelope, parts, self.signature)
    }
}
