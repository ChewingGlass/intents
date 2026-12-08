use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::SignedForm;

use crate::BunkerError;

/// The form of the owner's signature that a request names. An empty envelope is the raw text.
pub(crate) fn signed_form(envelope: &[u8]) -> Result<SignedForm<'_>> {
    SignedForm::parse(envelope).map_err(|_| BunkerError::BadEnvelope.into())
}

/// Verifies the owner's signature of `text` in `form`. The program renders the text, and rebuilds
/// the off-chain message around it from the request's header.
pub(crate) fn verify(owner: &Address, form: &SignedForm<'_>, signature: &[u8; 64], text: &str) -> Result<()> {
    let preamble = form.preamble(&owner.to_bytes(), &[text.as_bytes()]).map_err(|_| BunkerError::BadEnvelope)?;
    let [domain, wire, length] = preamble.pieces();

    brine_ed25519::verify_strict(owner, signature, &[domain, wire, length, text.as_bytes()])
        .map_err(|_| BunkerError::WrongSignature.into())
}
