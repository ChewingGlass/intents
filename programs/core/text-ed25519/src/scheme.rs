//! The Ed25519 scheme: an owner signs the raw text, or a Solana off-chain message around it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_bunker_text::offchain::SignedForm;
use intents_owner_schemes::{Ed25519, OwnerScheme};
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::VectorTextError;

pub const KEY_LEN: usize = 32;
pub const SIGNATURE: SignatureLocation = SignatureLocation::Inline(Ed25519::SIGNATURE_LEN);

/// An Ed25519 identity is the key and nothing that `Expand` adds.
pub fn expand(_key: &[u8], added: &[u8]) -> Result<()> {
    require!(added.is_empty(), ProgramError::InvalidAccountData);

    Ok(())
}

/// Refuses a signature that the key did not make over `parts`, inside the envelope when there is one.
pub fn verify(key: &[u8], added: &[u8], envelope: &[u8], parts: &[&[u8]], signature: &[u8]) -> Result<()> {
    expand(key, added)?;
    let key = key.try_into().map_err(|_| ProgramError::InvalidAccountData)?;
    let form = SignedForm::parse(envelope).map_err(|_| ProgramError::InvalidInstructionData)?;
    let preamble = form.preamble(key, parts).map_err(|_| ProgramError::InvalidInstructionData)?;
    let message: Vec<&[u8]> = preamble.pieces().into_iter().chain(parts.iter().copied()).collect();

    Ed25519::verify(key, &message, signature).map_err(|_| VectorTextError::WrongSignature.into())
}

#[cfg(kani)]
mod proofs;
