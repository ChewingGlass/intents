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
    pub(crate) fn as_signature(&self) -> OwnerSignature<'a> {
        OwnerSignature::new(self.kind, self.bytes)
    }

    /// The signature, when its kind is the one that `bunker` records. The kind in the request never
    /// selects the scheme.
    pub(crate) fn of_owner(&self, bunker: &BunkerV2) -> Result<OwnerSignature<'a>> {
        require!(self.kind == bunker.owner_kind()?.get(), BunkerError::WrongOwnerKind);

        Ok(self.as_signature())
    }

    pub(crate) fn hash(&self) -> SignatureHash {
        SignatureHash::of(self.as_signature())
    }
}

/// The form of the owner's signature that a request names. An empty envelope is the raw text.
pub(crate) fn signed_form(envelope: &[u8]) -> Result<SignedForm<'_>> {
    SignedForm::parse(envelope).map_err(|_| BunkerError::BadEnvelope.into())
}

/// Verifies the owner's signature of `text` in `form` with the scheme of the bunker's owner kind.
/// The program renders the text, and rebuilds the off-chain message around it from the request's
/// header.
pub(crate) fn verify(
    bunker: &BunkerV2,
    form: &SignedForm<'_>,
    signature: &OwnerSignatureArgs<'_>,
    text: &str,
) -> Result<()> {
    let signature = signature.as_signature();
    let owner = bunker.owner.to_bytes();
    let preamble = form.preamble(&owner, &[text.as_bytes()]).map_err(|_| BunkerError::BadEnvelope)?;
    let [domain, wire, length] = preamble.pieces();
    let message = [domain, wire, length, text.as_bytes()];
    let verified = match bunker.owner_kind()? {
        OwnerKind::Ed25519 => signature.verify::<Ed25519>(&owner, &message),
    };

    verified.map_err(|error| match error {
        SchemeError::WrongKind => BunkerError::WrongOwnerKind.into(),
        SchemeError::WrongSignature => BunkerError::WrongSignature.into(),
    })
}
