//! The bytes that a Vector owner signed for a text: the raw text, or a Solana off-chain message of it.
//! A wallet that signs for a Ledger signs the off-chain message. `Verify` carries the message's header
//! as its envelope, and the verifier rebuilds the message around the text that it renders.
//!
//! allow-verbose: a client builds the envelope bytes from this JSON.
//! The verifier answers a wallet with the form as JSON. Keys and the application domain are base58:
//!
//! ```text
//! { "kind": "text" }
//! { "kind": "offchainV0", "applicationDomain": "...", "format": 0 | 1 | 2, "signers": ["..."] }
//! { "kind": "offchainV1", "signers": ["..."] }
//! ```

use core::fmt;
use core::ops::Range;

use intents_owner_schemes::offchain::{EnvelopeError, SignedForm};
use intents_planner::json::base58;
use intents_planner::Transaction;
use intents_spec::Address;
use serde_json::{json, Value};

use super::{SignatureSlot, VectorTransaction};

/// The `u16` envelope length in the head of `Verify` (`VerifyRequestV2`), and where the envelope
/// starts, right after the head.
pub(crate) const ENVELOPE_LENGTH: Range<usize> = 2..4;
pub(crate) const ENVELOPE_START: usize = 8;

/// Why the bytes that an owner signed cannot authorize a Vector text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedTextError {
    Envelope(EnvelopeError),
    /// An off-chain message names 32-byte Ed25519 signers. An ML-DSA-44 owner signs only the raw text.
    RawTextOnly,
}

impl fmt::Display for SignedTextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Envelope(error) => write!(formatter, "the owner signed {error}"),
            Self::RawTextOnly => formatter.write_str("an ML-DSA-44 owner signs only the raw text"),
        }
    }
}

impl From<SignedTextError> for String {
    fn from(error: SignedTextError) -> Self {
        error.to_string()
    }
}

/// The envelope of a call's text and the bytes that the owner signed. [`VectorTransaction::signed_text`] is
/// its only constructor, so the envelope heads this call's text and names its owner.
#[derive(Clone, Debug)]
pub struct SignedText<'c> {
    call: &'c VectorTransaction,
    envelope: Vec<u8>,
    message: Vec<u8>,
}

impl VectorTransaction {
    /// The text in the off-chain message that `envelope` heads. An empty envelope is the raw text.
    pub fn signed_text(&self, envelope: Vec<u8>) -> Result<SignedText<'_>, SignedTextError> {
        if envelope.is_empty() {
            return Ok(SignedText { call: self, envelope, message: self.text.signed.as_bytes().to_vec() });
        }

        let owner: &[u8; 32] = self.key.as_slice().try_into().map_err(|_| SignedTextError::RawTextOnly)?;
        let content = [self.text.signed.as_bytes()];
        let form = SignedForm::parse(&envelope).map_err(SignedTextError::Envelope)?;
        let message = form.preamble(owner, &content).map_err(SignedTextError::Envelope)?.message(&content);

        Ok(SignedText { call: self, envelope, message })
    }
}

impl SignedText<'_> {
    pub fn envelope(&self) -> &[u8] {
        &self.envelope
    }

    /// The bytes that the owner's signature covers.
    pub fn message(&self) -> &[u8] {
        &self.message
    }

    /// The call's transaction with the envelope and the owner's `signature` in its `Verify`. A call
    /// whose signature buffer holds the signature keeps it out of `Verify`.
    pub fn transaction(&self, signature: &[u8]) -> Result<Transaction, String> {
        let mut transaction = self.call.transaction.clone();
        let verify = transaction.instructions.first_mut().ok_or("missing Vector Verify")?;
        let length = u16::try_from(self.envelope.len()).map_err(crate::text)?;
        if verify.data.get(ENVELOPE_LENGTH) != Some(&[0, 0][..]) {
            return Err("the Vector Verify has no empty envelope".to_owned());
        }

        verify.data.splice(ENVELOPE_LENGTH, length.to_le_bytes());
        verify.data.splice(ENVELOPE_START..ENVELOPE_START, self.envelope.iter().copied());
        if self.call.signature == SignatureSlot::Inline {
            verify.data.extend_from_slice(signature);
        }

        Ok(transaction)
    }
}

/// The JSON of a signed form, as the verifier answers it to a wallet.
pub fn signed_form_json(form: &SignedForm<'_>) -> Value {
    let keys = |keys: &[[u8; 32]]| keys.iter().map(|key| base58(&Address(*key))).collect::<Vec<_>>();

    match form {
        SignedForm::Text => json!({ "kind": "text" }),
        SignedForm::OffchainV0(header) => json!({
            "kind": "offchainV0",
            "applicationDomain": base58(&Address(*header.application_domain())),
            "format": u8::from(header.format()),
            "signers": keys(header.signers().keys()),
        }),
        SignedForm::OffchainV1(header) => json!({ "kind": "offchainV1", "signers": keys(header.signers().keys()) }),
    }
}

#[cfg(test)]
mod tests;
