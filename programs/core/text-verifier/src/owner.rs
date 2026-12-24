//! The owner's signature over the whole text, by the key that the Vector account holds. The
//! signature ends the data of `Verify`, or a signature buffer holds it.

use anchor_lang::prelude::*;
use intents_owner_schemes::offchain::{Preamble, SignedForm};
use intents_vector_text::wallet::Identity;

use crate::account::{identity, VectorAccount};
use crate::signature_buffer::SignatureBufferView;
use crate::{SignatureScheme, VerifierProgram};

/// The owner's signature and the form of the message that it signs.
pub struct OwnerSignature<'a> {
    pub form: SignedForm<'a>,
    pub signature: HeldSignature<'a>,
}

/// Where `Verify` holds the owner's signature.
#[derive(Clone, Copy)]
pub enum HeldSignature<'a> {
    /// The end of the data of `Verify`.
    Inline(&'a [u8]),
    /// The signature buffer that the request names.
    Buffer(SignatureBufferView<'a>),
}

impl OwnerSignature<'_> {
    /// Reads the key from `vector` only now, so that no borrow of the wallet spans the registry CPI.
    pub fn check<P: VerifierProgram>(&self, vector: &VectorAccount<P>, parts: [&[u8]; 2]) -> Result<()> {
        let data = vector.data()?;
        let identity = identity::<P>(&data)?;
        let buffered;
        let signature = match self.signature {
            HeldSignature::Inline(signature) => signature,
            HeldSignature::Buffer(buffer) => {
                buffered = buffer.signature()?;
                &*buffered
            }
        };

        verify_owner::<P::Scheme>(identity, self.form, parts, signature)
    }
}

/// Refuses a signature that the owner of `identity` did not make over the text `parts` in `form`.
pub fn verify_owner<S: SignatureScheme>(
    identity: Identity<'_>,
    form: SignedForm<'_>,
    parts: [&[u8]; 2],
    signature: &[u8],
) -> Result<()> {
    let key = S::public_key(identity.key, identity.added)?;
    let preamble = match (S::envelope_signer(key), form) {
        (Some(signer), form) => form.preamble(signer, &parts).map_err(|_| ProgramError::InvalidInstructionData)?,
        (None, SignedForm::Text) => Preamble::Text,
        (None, SignedForm::OffchainV0(_) | SignedForm::OffchainV1(_)) => {
            return Err(ProgramError::InvalidInstructionData);
        }
    };

    let [domain, wire, length] = preamble.pieces();
    let [text, suffix] = parts;

    S::verify(key, &[domain, wire, length, text, suffix], signature)
}
