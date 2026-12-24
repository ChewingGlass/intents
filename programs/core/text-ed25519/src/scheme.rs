//! The Ed25519 scheme: an owner signs the raw text, or a Solana off-chain message around it.

use anchor_lang::prelude::*;
use intents_owner_schemes::ed25519;
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::VectorTextError;

use text_verifier::SignatureScheme;

pub struct Ed25519Text;

impl SignatureScheme for Ed25519Text {
    const KEY_LEN: usize = 32;
    const SIGNATURE: SignatureLocation = SignatureLocation::Inline(ed25519::SIGNATURE_LEN);

    type PublicKey = [u8; 32];

    /// An Ed25519 identity is the key and nothing that `Expand` adds.
    fn public_key<'a>(key: &'a [u8], added: &'a [u8]) -> Result<&'a [u8; 32]> {
        require!(added.is_empty(), ProgramError::InvalidAccountData);

        key.try_into().map_err(|_| ProgramError::InvalidAccountData)
    }

    /// The owner signs the text, or a Solana off-chain message around it that names the key.
    fn envelope_signer(key: &[u8; 32]) -> Option<&[u8; 32]> {
        Some(key)
    }

    fn verify(key: &[u8; 32], message: &[&[u8]], signature: &[u8]) -> Result<()> {
        ed25519::verify(key, message, signature).map_err(|_| VectorTextError::WrongSignature.into())
    }
}

#[cfg(kani)]
mod proofs;
