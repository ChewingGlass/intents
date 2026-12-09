use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_bunker_text::SignatureHash;
use sdp_intents_owner_schemes::{Ed25519, OwnerKind, OwnerSignature, SchemeError};

use crate::state::BunkerV2;
use crate::BunkerError;

/// The owner's signature as the instruction args carry it: the owner kind, then the bytes. Only
/// the module of the kind in `sdp-intents-owner-schemes` reads the bytes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct OwnerSignatureArgs<'a> {
    pub kind: u8,
    pub bytes: &'a [u8],
}

impl<'a> OwnerSignatureArgs<'a> {
    /// The signature, when its kind is the one that `bunker` records. The kind in the request never
    /// selects the scheme.
    pub(crate) fn of_owner(&self, bunker: &BunkerV2) -> Result<OwnerSignature<'a>> {
        require!(self.kind == bunker.owner_kind()?.get(), BunkerError::WrongOwnerKind);

        Ok(OwnerSignature::new(self.kind, self.bytes))
    }

    pub(crate) fn hash(&self) -> SignatureHash {
        SignatureHash::of(OwnerSignature::new(self.kind, self.bytes))
    }
}

/// The form of the owner's signature that a request names. An empty envelope is the raw text.
pub(crate) fn signed_form(envelope: &[u8]) -> Result<SignedForm<'_>> {
    SignedForm::parse(envelope).map_err(|_| BunkerError::BadEnvelope.into())
}

/// Verifies the owner's signature of the text, given in parts, in `form` with the scheme of the
/// bunker's owner kind.
pub(crate) fn verify(
    bunker: &BunkerV2,
    form: &SignedForm<'_>,
    signature: &OwnerSignatureArgs<'_>,
    text: &[&[u8]],
) -> Result<()> {
    let signature = signature.of_owner(bunker)?;

    verify_owner(bunker.owner_kind()?, &bunker.owner, form, signature, text).map_err(Into::into)
}

/// The owner signed the text, given in parts, as it is or inside the off-chain message that `form`
/// heads. The program renders the text, and rebuilds the message around it from the request's
/// header. `proofs.rs` checks it. It is inlined, so the handler pays no extra call.
#[inline(always)]
pub(crate) fn verify_owner(
    kind: OwnerKind,
    owner: &Address,
    form: &SignedForm<'_>,
    signature: OwnerSignature<'_>,
    text: &[&[u8]],
) -> core::result::Result<(), BunkerError> {
    let owner = owner.to_bytes();
    let preamble = form.preamble(&owner, text).map_err(|_| BunkerError::BadEnvelope)?;
    let message: Vec<&[u8]> = preamble.pieces().into_iter().chain(text.iter().copied()).collect();
    let verified = match kind {
        OwnerKind::Ed25519 => signature.verify::<Ed25519>(&owner, &message),
    };

    verified.map_err(|error| match error {
        SchemeError::WrongKind => BunkerError::WrongOwnerKind,
        SchemeError::WrongSignature => BunkerError::WrongSignature,
    })
}
